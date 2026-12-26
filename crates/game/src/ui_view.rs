//! KOTOR's screens in the game: each frame the open screens step with the
//! frame's input (`ui_input`) and draw over everything else: a camera of
//! their own draws them into an image the window's size, and another,
//! on whatever the scene draws into (so headless captures show them too),
//! composites it over the world in gamma space (`ui_composite`).
//!
//! The draw list goes to the GPU as runs of quads that share a texture,
//! in the list's order, each run nearer the camera than the last; a
//! quad's clip is cut on the CPU. Images and colours go as their sRGB
//! bytes, unconverted, so the screens blend as KOTOR's do.
//!
//! Intents that leave the screens wait in `UiIntents` for the systems
//! that act on them; `UiOpen` says whether any screen is open.
//!
//! In play, what is drawn over play and the screens are stacked by
//! `ui::over_play::OverPlay::compose`. KOTOR's HUD (`ui::screens::hud`) is
//! the first layer while it shows. `KotorHud` says it is in use (the
//! fight's own HUD then stands down).
//!
//! The floating target block and the floating words follow points in the
//! world. They are placed again in `PostUpdate`, after the scene's camera
//! has its place for the frame, and the changed layers are drawn again
//! there (`float_layers`, `Floated`).

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::camera::{
    ClearColorConfig, OrthographicProjection, Projection, RenderTarget, ScalingMode, SubCameraView,
};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::MouseWheel;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::window::{CursorOptions, PrimaryWindow};
use ui::assets::GuiAssets;
use ui::draw::{DrawList, Quad, TextureId, turn};
use ui::intent::Intent;
use ui::raster::texel;
use ui::screen::Stack;
use ui::screens::action_bar::ActionBar;
use ui::screens::tab::Page;
use ui::vm::ViewModel;

use console::UiRequests;

use crate::lifecycle_view::OverlayCamera;
use crate::ui_composite::{UiComposite, UiCompositePlugin};
use crate::ui_input::{Held, gather};
use crate::ui_material::{UiMaterial, UiMaterialPlugin, UiParams};

/// The screens' render layer: nothing else is on it.
pub const LAYER: usize = 9;

/// The open screens, what they draw with and what they show.
#[derive(Resource)]
pub struct Ui {
    pub stack: Stack,
    pub assets: Option<GuiAssets>,
    pub vm: ViewModel,
    picker_down: Option<std::time::Duration>,
    pub(crate) sandbox_scope: Option<vfs::Game>,
    pub(crate) layers: Vec<DrawList>,
    /// Semantic role of each entry in `layers` (1:1 with `layers`, Phase 3.3a).
    pub(crate) layer_roles: Vec<ui::over_play::LayerRole>,
    /// The console's `nav`, `type` and `back`, for this frame's step.
    scripted: Vec<Vec<String>>,
    /// Where the console's `ui down` and `ui drag` hold the main button
    /// down, until `ui up` lets it go.
    scripted_hold: Option<[f32; 2]>,
    /// The right stick's sideways push a script holds (`ui turn X`).
    scripted_turn: f32,
    /// What is drawn over play: KOTOR's HUD as last drawn, the floating
    /// target block's hold, and the layouts of barks, the conversation, the
    /// status summary and the area transition panel, once read.
    over: ui::over_play::OverPlay,
    /// How many times the game's settings changed in `vm.settings`
    /// (`Settings::shown`).
    pub(crate) settings_revision: u32,
    /// The datapad (its item id) whose box the status summary shows now
    /// (`progress`): while the box is up, the journal key opens the
    /// inventory on it instead of opening the journal.
    pub(crate) datapad_up: Option<u32>,
    /// The datapad the journal key opened the inventory on, whose box
    /// `progress` then takes down.
    pub(crate) datapad_read: Option<u32>,
    /// Screen hotkeys the console pressed (`ui hotkey journal`), for this
    /// frame's step, by their screens' names.
    hotkeys: Vec<String>,
    /// The display's physical pixels to each of the window's logical
    /// pixels, as of the last step (`UiInput::scale_factor`).
    scale_factor: f32,
    /// The free pointer this frame (window pixels).
    float_pointer: Option<[f32; 2]>,
    /// The floating target block and the floating words, which are placed
    /// after the camera moves (`float_layers`).
    floating: Floating,
    /// The status summary's OK as last drawn (window pixels: left, top,
    /// width, height), whether the pointer is over it, and whether the
    /// player pressed it since `progress` last looked.
    summary_ok: Option<[f32; 4]>,
    pub(crate) summary_hover: bool,
    pub(crate) summary_closed: bool,
    /// The run has no window (`scene::Headless`).
    headless: bool,
    /// The player hid the HUD with the Hide interface key (`play_keys`).
    /// Any open screen shows it again.
    pub(crate) hud_hidden: bool,
    /// Photo mode's corner lines while photo mode is on (`photo_mode`).
    /// The rest of the interface is hidden meanwhile, and the player's own
    /// Hide interface choice is kept for after.
    pub(crate) photo: Option<ui::screens::photo::Lines>,
    /// Every save on disk with the game it belongs to, as last read
    /// (`save_view::refresh`). `vm.saves` lists only the saves of the
    /// campaign the menu or the game is on now.
    pub(crate) all_saves: Vec<(vfs::Game, ui::vm::SaveView)>,
    /// The campaign `vm.saves` was last filtered for.
    pub(crate) saves_for: Option<vfs::Game>,
    /// Built-in native combat modes available in this build, used when
    /// populating `vm.combat` on campaign switches and startup.
    pub(crate) combat_modes: sim::CombatModeRegistry,
    /// The player pressed a key, a pad's button, the mouse's button or its
    /// wheel this frame, typed, or holds the mouse's button down
    /// (`rest_scene`).
    pressed: bool,
}

/// The floating target block and the words floating over creatures. Both
/// follow points in the world, so they are placed in `PostUpdate`, after the
/// scene's camera has its place for the frame (`float_layers`). `step` runs
/// before the camera moves. It puts both into the frame's layers as they
/// were last placed, and notes here where they stand.
#[derive(Default)]
struct Floating {
    /// The window `step` laid the frame's layers out in.
    window: (f32, f32),
    /// The floating target block and the reticle round the target, as last
    /// placed, while either shows.
    block: Option<DrawList>,
    /// The floating words as last placed, while there are any.
    words: Option<DrawList>,
    /// Where the block's quads start among the HUD's quads this frame. It
    /// is set while `step` made the HUD.
    block_at: Option<usize>,
    /// The HUD's layer is the first of this frame's layers. The floating
    /// words are the second layer while there are any.
    shown: bool,
    /// The target's point on the screen that the block in this frame's
    /// layers was placed with.
    point: Option<ui::vm::TargetPoint>,
    /// `float_layers` changed this frame's layers.
    changed: bool,
}

impl Ui {
    /// Tag of the HUD control currently hovered by the free pointer, if any.
    pub fn hovered_hud_tag(&self) -> Option<String> {
        self.over.hud.hovered().map(str::to_string)
    }

    /// Window-pixel centre of visible HUD control `tag`, for scripted cursor
    /// placement (`ui cursor hud TAG`).
    pub(crate) fn hud_control_centre(&mut self, tag: &str) -> Option<[f32; 2]> {
        let assets = self.assets.as_mut()?;
        let window = self.floating.window;
        if window.0 < 1.0 || window.1 < 1.0 {
            return None;
        }
        self.over.hud.control_centre(assets, &self.vm, window, tag)
    }

    /// Synchronous HUD pointer capture check for the current frame's cursor
    /// position, so view mods and the Classic HUD never see a 1-frame-stale
    /// capture flag.
    pub fn captures_hud_point(&mut self, point: [f32; 2]) -> bool {
        if !self.floating.shown || self.stack.is_open() {
            return false;
        }
        let Some(assets) = self.assets.as_mut() else {
            return false;
        };
        let window = self.floating.window;
        if window.0 < 1.0 || window.1 < 1.0 {
            return false;
        }
        self.over.captures(assets, &self.vm, window, point)
    }

    /// The screens of `stack`, drawn from `assets` and showing `vm`, before
    /// their first frame. `headless` says that the run has no window.
    pub fn new(stack: Stack, assets: Option<GuiAssets>, vm: ViewModel, headless: bool) -> Ui {
        Ui {
            stack,
            assets,
            vm,
            picker_down: None,
            sandbox_scope: None,
            layers: Vec::new(),
            layer_roles: Vec::new(),
            scripted: Vec::new(),
            scripted_hold: None,
            scripted_turn: 0.0,
            over: ui::over_play::OverPlay::default(),
            settings_revision: 0,
            datapad_up: None,
            datapad_read: None,
            hotkeys: Vec::new(),
            scale_factor: 1.0,
            float_pointer: None,
            floating: Floating::default(),
            summary_ok: None,
            summary_hover: false,
            summary_closed: false,
            headless,
            hud_hidden: false,
            photo: None,
            all_saves: Vec::new(),
            saves_for: None,
            combat_modes: sim::CombatModeRegistry::new(),
            pressed: false,
        }
    }

    /// The target's point on the screen that the floating target block in
    /// this frame's layers was placed with (`float_layers`). None while no
    /// block floats.
    pub(crate) fn block_point(&self) -> Option<ui::vm::TargetPoint> {
        self.floating.point
    }

    /// Where the floating target block was last placed (`hud::FloatHold`):
    /// its left, its top and its height in the HUD's frame pixels.
    pub(crate) fn block_placed(&self) -> Option<(i32, i32, i32)> {
        self.over.hud.float.placed
    }

    /// Whether the status summaries stand in the window's corner rather
    /// than in its middle. They do when the Interface option "Notifications
    /// in the corner" is on, and always in a headless run. Nobody can press
    /// the OK of a summary waiting in the middle of a headless run, and while
    /// it waits the run could not target or use anything.
    pub(crate) fn corner_notices(&self) -> bool {
        self.headless || ui::draw::kjk_option(&self.vm.settings, ui::draw::CORNER_NOTICES)
    }

    /// The conversation screen placed for what it shows now, in a window
    /// of `window` pixels, while there is a conversation and its layout
    /// reads.
    pub fn dialog_placed(&mut self, window: (f32, f32)) -> Option<ui::screens::dialog::Placed> {
        let (over, mut frame) = over_parts(self)?;
        over.dialog_placed(&mut frame, window)
    }

    /// Resolves a pointer position on the active conversation overlay (either a
    /// replacement `ui/dialog.toml` surface or the stock dialog screen).
    pub fn dialog_hit_at(
        &mut self,
        window: (f32, f32),
        point: [f32; 2],
    ) -> Option<ui::over_play::DialogHit> {
        let (over, mut frame) = over_parts(self)?;
        over.dialog_hit_at(&mut frame, window, point)
    }

    /// Whether an active mod replaces the stock conversation screen
    /// (`replaces = ["ui.dialog"]`).
    pub fn replaces_dialog(&self) -> bool {
        self.assets
            .as_ref()
            .is_some_and(|a| a.replaces(ui::assets::Surface::Dialog))
    }

    /// Page size configured by the active replacement dialog layout (for
    /// example a `radial_wheel`'s `slots`), falling back to 6.
    pub fn dialog_page_size(&mut self) -> usize {
        match self.assets.as_ref() {
            Some(assets) => self.over.dialog_page_size(assets),
            None => ui::bus::DEFAULT_DIALOG_PAGE_SIZE,
        }
    }
}

/// Whether KOTOR's HUD is drawn this frame.
#[derive(Resource, Default)]
pub struct KotorHud(pub bool);

/// Intents the screens raised for the game (sessions, actions, settings).
#[derive(Resource, Default)]
pub struct UiIntents(pub Vec<Intent>);

/// Whether a screen is open (the character idles, the cursor is free).
#[derive(Resource, Default)]
pub struct UiOpen {
    pub is_open: bool,
    pub live_overlay: bool,
    /// A text field owns the movement keys until it loses focus.
    pub typing: bool,
}

/// The camera that composites the screens over the world, the window's
/// size (what the screens are laid out in).
#[derive(Component)]
pub(crate) struct UiCamera;

/// The camera that draws the screens into their image.
#[derive(Component)]
struct ScreensCamera;

/// After the screens stepped: their intents for this frame are in
/// `UiIntents`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stepped;

/// Runs after [`Stepped`] and before `Outgoing` action senders so external
/// HUD plugins can dispatch click events in the same relative order as clicks
/// handled inside `ui_view::step`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct HudEventsDispatched;

/// The floating target block and the floating words are placed with the
/// frame's camera and drawn (`float_layers`). What projects their points
/// onto the screen runs before this set.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Floated;

/// The keyboard's and the mouse's buttons, when there are any.
type Buttons<'w> = (
    Option<Res<'w, ButtonInput<KeyCode>>>,
    Option<Res<'w, ButtonInput<MouseButton>>>,
);

/// A game's state the screens read: its snapshots, the keys, which of the
/// screens the keys may open, and where Escape goes when the menu may not
/// open.
type InGame<'w> = (
    Option<Res<'w, crate::sim_host::PresentedSnapshot>>,
    Option<Res<'w, crate::pad::Actions>>,
    Option<Res<'w, InGameScreens>>,
    MessageWriter<'w, MenuKeyPressed>,
);

/// Which of kjk's own in-game screens the player may open in play. A game
/// built on kjk that draws its own menu and its own play screens inserts
/// this resource, so that the player sees only one set of screens.
///
/// Without the resource, or with its default, every screen opens. The
/// setting covers the menu that Escape (or a pad's Start) opens, and the
/// nine screens of `InGameScreen`.
///
/// A screen left out does not open from its key or from the HUD. The
/// HUD's minimap, its menu buttons and the leader's portrait follow the
/// setting. The HUD hides its menu buttons for the screens left out. The
/// minimap and the leader's portrait stay shown, but they no longer light
/// up or make a sound when the pointer is over them.
///
/// A button that a view mod makes with `@hud:open:<screen>` is different.
/// It stays drawn and still lights up under the pointer, because kjk does
/// not know which of a view mod's controls open a screen. Only its click
/// follows the setting. A click on it for a screen left out opens nothing
/// and makes no sound.
///
/// A screen left out also does not open from another of kjk's screens.
/// The stack refuses every open and every swap to it that a screen asks
/// for (`ui::screen::Stack::follow`). That covers the bar at the top of
/// kjk's in-game screens, the journal's Messages button and the abilities
/// page's Action bar button. The bar and those two buttons hide their
/// buttons for a screen left out, and the bar's shoulder buttons (a pad's
/// LB and RB) pass over it. With `menu` false, kjk's menu is left out in
/// the same way, but the HUD's options button stays shown. Back on the
/// action bar setup closes it when the abilities page is left out. A key
/// whose screen is left out still closes that screen when it is open.
///
/// kjk does not clear the keys' presses. `pad::Actions` keeps the screens'
/// keys while a screen, a movie or a conversation has the keys, so a game
/// that reads them must check for itself whether kjk's screens are open
/// (`UiOpen`), a movie plays, or a conversation runs.
///
/// The setting does not cover any other screen. That includes the
/// settings screens, the save and load screens, and any other screen that
/// a view mod's HUD button opens with `@hud:open:<name>`. It also does not
/// cover the console, conversations, loading screens, or a screen that a
/// script or the game itself opens.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct InGameScreens {
    /// Whether Escape (or a pad's Start), with no screen open, opens kjk's
    /// menu, and whether the HUD's options button and the bar's options
    /// tab open it. When this is false, none of them opens the menu.
    /// Instead, each press of Escape or Start and each click on the HUD's
    /// options button sends `MenuKeyPressed` once. Escape during a
    /// conversation sends the message too, so the game decides what Escape
    /// does there. A press sends the message only when no screen is open.
    /// It sends nothing in photo mode, while the console is open, or during
    /// a movie or the startup splash.
    pub menu: bool,
    /// The screens that may open. A screen not in this set opens neither
    /// from its key nor from the HUD, and has no tab on the bar.
    pub screens: std::collections::BTreeSet<InGameScreen>,
}

/// One of kjk's in-game screens that a key of play opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InGameScreen {
    Inventory,
    Equipment,
    Character,
    Messages,
    Journal,
    Map,
    Party,
    Abilities,
    /// The action bar setup.
    ActionBar,
}

impl InGameScreen {
    /// Every one of the screens, in the order of the keys.
    pub const ALL: [InGameScreen; 9] = [
        InGameScreen::Inventory,
        InGameScreen::Equipment,
        InGameScreen::Character,
        InGameScreen::Messages,
        InGameScreen::Journal,
        InGameScreen::Map,
        InGameScreen::Party,
        InGameScreen::Abilities,
        InGameScreen::ActionBar,
    ];

    /// The screen named `name` in kjk's screens (`map`, `equip`), if it is
    /// one of these.
    fn named(name: &str) -> Option<InGameScreen> {
        HOTKEYS
            .iter()
            .find(|(_, _, key_screen)| *key_screen == name)
            .map(|(_, screen, _)| *screen)
    }
}

impl Default for InGameScreens {
    /// Every screen opens.
    fn default() -> InGameScreens {
        InGameScreens {
            menu: true,
            screens: InGameScreen::ALL.into_iter().collect(),
        }
    }
}

impl InGameScreens {
    /// No screen opens from the keys of play, and Escape sends
    /// `MenuKeyPressed`.
    pub fn none() -> InGameScreens {
        InGameScreens {
            menu: false,
            screens: Default::default(),
        }
    }

    /// Whether `screen` may open.
    pub fn opens(&self, screen: InGameScreen) -> bool {
        self.screens.contains(&screen)
    }
}

/// Whether the screen named `screen` may open from a HUD button or the
/// bar's tab. kjk's menu follows `InGameScreens::menu`, and the screens of
/// `InGameScreen` follow `InGameScreens::screens`. Any other screen opens,
/// and so does every screen when there is no setting.
fn hud_opens(screens: Option<&InGameScreens>, screen: &str) -> bool {
    let Some(screens) = screens else {
        return true;
    };
    let name = screen.split(':').next().unwrap_or(screen);
    if name == "options_in_game" {
        return screens.menu;
    }
    InGameScreen::named(name).is_none_or(|screen| screens.opens(screen))
}

/// Whether the screen named `screen` is kjk's menu.
fn is_menu(screen: &str) -> bool {
    screen.split(':').next() == Some("options_in_game")
}

/// The screens that the setting leaves out, by name
/// (`ViewModel::shut_screens`). They are the screens of `InGameScreen`
/// that it does not allow, then kjk's menu (`options_in_game`) when
/// `menu` is false. There are none without the setting.
fn shut_screens(screens: Option<&InGameScreens>) -> impl Iterator<Item = &'static str> + '_ {
    let keys: &'static [(crate::settings::Action, InGameScreen, &'static str)] = &HOTKEYS;
    screens.into_iter().flat_map(move |screens| {
        (keys.iter())
            .filter(move |(_, screen, _)| !screens.opens(*screen))
            .map(|(_, _, name)| *name)
            .chain((!screens.menu).then_some("options_in_game"))
    })
}

/// What a click on the HUD does under the setting (`hud_click`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum HudClick {
    /// The click opens the screen with this name, with the click's sound.
    Open(String),
    /// The click is on a button for a screen left out. Nothing opens, and
    /// no sound plays.
    Silent,
    /// The click is on the HUD's options button while kjk's menu is left
    /// out. It plays the click's sound and sends `MenuKeyPressed` once.
    AskMenu,
    /// The click opens no screen, and `step` carries it out with its sound.
    Other,
}

/// What the HUD click `click` does under `screens`. The minimap opens the
/// map. A menu button, the leader's portrait and a view mod's
/// `@hud:open:<screen>` button open their screen (`HudAction::Open`).
/// Each of them opens its screen only if `hud_opens` allows it.
fn hud_click(screens: Option<&InGameScreens>, click: &ui::hud_layer::Click) -> HudClick {
    use ui::bus::HudAction;
    use ui::hud_layer::Click;
    let screen = match click {
        Click::Map | Click::Hud(HudAction::Minimap) => "map",
        Click::Hud(HudAction::Open(screen)) => screen.as_str(),
        _ => return HudClick::Other,
    };
    if hud_opens(screens, screen) {
        HudClick::Open(screen.to_string())
    } else if is_menu(screen) {
        HudClick::AskMenu
    } else {
        HudClick::Silent
    }
}

/// The player pressed Escape (or a pad's Start) in play with no screen
/// open, or clicked the HUD's options button, while `InGameScreens::menu`
/// keeps kjk's menu from opening. A game built on kjk that draws its own
/// menu opens it on this message. It is sent once per press or click, and
/// also for a press during a conversation. A press of Escape or Start sends
/// it only when no screen is open. It sends nothing in photo mode, while the
/// console is open, or during a movie or the startup splash.
///
/// kjk cannot tell whether the game's own menu is open, so it also sends
/// the message for a press while that menu is open. The game should treat
/// the message as a toggle: it opens its menu when the menu is shut, and
/// closes it when it is open.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuKeyPressed;

/// A movie up (it takes the keys and the pointer), the pointer's state (a
/// HUD click only while it is free), and where a click on a portrait, its
/// pazaak icon, the solo mode button, or a target action goes.
type HudPointer<'w, 's> = (
    Option<Res<'w, crate::movie_view::Showing>>,
    Option<Res<'w, crate::splash::SplashShowing>>,
    Query<'w, 's, &'static CursorOptions, With<PrimaryWindow>>,
    (
        ResMut<'w, crate::leader_view::Picked>,
        ResMut<'w, crate::pazaak_view::WatchAsked>,
        ResMut<'w, crate::leader_view::SoloAsked>,
        ResMut<'w, crate::view_mods::HudEvents>,
    ),
    Option<ResMut<'w, crate::target_view::Acted>>,
);

/// Quads that share a texture, in draw order: positions, texture
/// coordinates and colours, four corners a quad.
struct Run {
    key: (TextureId, bool, bool),
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
}

/// A run's corners, texture coordinates and colours.
type Geometry = (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[f32; 4]>);

/// A run's entity: its mesh and what it was made of (a run drawn the same
/// as the frame before is not sent again), the material it has (none once
/// the materials are forgotten), whether it shows.
struct Shown {
    entity: Entity,
    mesh: Handle<Mesh>,
    geometry: Geometry,
    key: Option<(TextureId, bool, bool)>,
    shown: bool,
}

/// A run's quads as a mesh.
fn run_mesh((positions, uvs, colors): &Geometry) -> Mesh {
    let quads = positions.len() / 4;
    let indices: Vec<u32> = (0..quads as u32)
        .flat_map(|q| [0, 2, 1, 0, 3, 2].map(|i| q * 4 + i))
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors.clone())
    .with_inserted_indices(Indices::U32(indices))
}

/// Duration of the seamless KOTOR 1 <-> KOTOR 2 main menu wipe (seconds).
const SWITCH_DURATION: f32 = 0.48;

/// Active visual wipe between the previous campaign's menu snapshot and the
/// newly selected campaign's menu.
struct Transition {
    elapsed: f32,
    duration: f32,
    direction: f32,
    tint: [f32; 3],
}

impl Transition {
    fn for_campaign(target: vfs::Game) -> Transition {
        match target {
            vfs::Game::Kotor2 => Transition {
                elapsed: 0.0,
                duration: SWITCH_DURATION,
                direction: 1.0,
                // KOTOR 2 eerie emerald-teal accent.
                tint: [0.15, 0.88, 0.68],
            },
            _ => Transition {
                elapsed: 0.0,
                duration: SWITCH_DURATION,
                direction: -1.0,
                // KOTOR 1 Republic blue-steel accent.
                tint: [0.22, 0.65, 1.0],
            },
        }
    }
}

/// Coordinates a zero-stutter, single-frame-capture campaign switch on the
/// main menu (`waiting` -> GPU snapshot -> `captured` -> swap + `active` wipe).
#[derive(Resource, Default)]
pub(crate) struct CampaignSwitch {
    waiting: Option<vfs::Game>,
    captured: Option<vfs::Game>,
    active: Option<Transition>,
}

impl CampaignSwitch {
    pub(crate) fn busy(&self) -> bool {
        self.waiting.is_some() || self.captured.is_some() || self.active.is_some()
    }
}

/// Resets play-scoped UI state and re-opens the main menu (and an optional
/// disconnect/error message over it) when returning to the main menu in-process.
pub(crate) fn return_to_menu(world: &mut World, notice: Option<String>) {
    if let Some(mut intents) = world.get_resource_mut::<UiIntents>() {
        intents.0.clear();
    }
    if let Some(mut switch) = world.get_resource_mut::<CampaignSwitch>() {
        *switch = CampaignSwitch::default();
    }
    if let Some(mut kotor) = world.get_resource_mut::<KotorHud>() {
        kotor.0 = false;
    }
    if let Some(mut open) = world.get_resource_mut::<UiOpen>() {
        open.is_open = true;
    }
    if let Some(mut drawn) = world.get_resource_mut::<Drawn>() {
        drawn.fresh = REDRAWN;
    }
    {
        let mut composites = world.query::<&mut UiComposite>();
        for mut composite in composites.iter_mut(world) {
            composite.keep_world = false;
            composite.show_still = false;
            composite.docked = false;
            composite.capture = false;
            composite.progress = -1.0;
        }
    }
    if let Some(mut ui) = world.get_resource_mut::<Ui>() {
        let ui = &mut *ui;
        if let Some(assets) = ui.assets.as_mut() {
            assets.leave_module();
        }
        let prev = std::mem::take(&mut ui.vm);
        ui.vm = ViewModel {
            settings: prev.settings,
            movie_duels: prev.movie_duels,
            movie_duels_incomplete: prev.movie_duels_incomplete,
            keys: prev.keys,
            pad_keys: prev.pad_keys,
            pad_names: prev.pad_names,
            pad_kind: prev.pad_kind,
            pad_playing: prev.pad_playing,
            displays: prev.displays,
            antialias: prev.antialias,
            ultra_shadows: prev.ultra_shadows,
            baked_lighting: crate::lighting_bakes::offered(),
            fsr_failed: prev.fsr_failed,
            frame_gen_available: prev.frame_gen_available,
            frame_gen_failed: prev.frame_gen_failed,
            graphics_reverted: prev.graphics_reverted,
            saves: prev.saves,
            catalogue: prev.catalogue,
            new_game: prev.new_game,
            campaigns: prev.campaigns,
            credits: prev.credits,
            combat: prev.combat,
            session: ui::vm::SessionView {
                version: prev.session.version,
                campaign: ui.assets.as_ref().map(|a| a.game).or(prev.session.campaign),
                ..ui::vm::SessionView::default()
            },
            ..ViewModel::default()
        };
        ui.layers.clear();
        ui.layer_roles.clear();
        ui.scripted.clear();
        ui.scripted_hold = None;
        ui.scripted_turn = 0.0;
        ui.over = ui::over_play::OverPlay::default();
        ui.datapad_up = None;
        ui.datapad_read = None;
        ui.hotkeys.clear();
        ui.float_pointer = None;
        ui.floating = Floating::default();
        ui.summary_ok = None;
        ui.summary_hover = false;
        ui.summary_closed = false;
        ui.hud_hidden = false;
        ui.photo = None;
        ui.saves_for = None;
        ui.pressed = false;
        ui.stack.veil_world = false;
        ui.stack.clear();
        ui.stack.open("main_menu", &ui.vm);
        if let Some(notice) = notice {
            ui.vm.session.error = Some(notice);
            ui.stack.open("message", &ui.vm);
        }
    }
}

/// The GPU side: the camera, each run's entity and mesh, and the images
/// and materials made so far.
#[derive(Resource, Default)]
pub(crate) struct Drawn {
    camera: Option<Entity>,
    /// The screens' camera, its target image, and the transition snapshot image.
    screens: Option<(Entity, Handle<Image>, Handle<Image>)>,
    runs: Vec<Shown>,
    images: BTreeMap<TextureId, Handle<Image>>,
    materials: BTreeMap<(TextureId, bool, bool), Handle<UiMaterial>>,
    layers: Vec<DrawList>,
    size: Vec2,
    /// The assets' `released` these copies were kept at.
    released: u32,
    /// Frames left to draw the screens' image again after a change (their
    /// meshes, textures and size reach the GPU over the next frames); none,
    /// and it keeps what it shows, its camera resting.
    fresh: u8,
    /// A shown run shows a 3D view (`gui_scene`), which moves of itself.
    live: bool,
}

impl Drawn {
    /// Whether a shown run shows a 3D view, which moves of itself.
    pub(crate) fn live(&self) -> bool {
        self.live
    }

    /// Whether the meshes on the GPU side were made from `ui`'s layers as
    /// they are now.
    pub(crate) fn shows(&self, ui: &Ui) -> bool {
        self.layers == ui.layers
    }
}

/// How many frames the screens' image is drawn after a change.
const REDRAWN: u8 = 3;

/// The name of the layer of the page that fades over the datapad as it
/// leaves for play (`ui::motion`). No screen of the stack has this name.
const PAGE_FADING: &str = "page_fading";

pub struct UiViewPlugin<H> {
    assets: std::sync::Mutex<Option<GuiAssets>>,
    pending: std::sync::Mutex<Option<std::thread::JoinHandle<Result<GuiAssets, String>>>>,
    start: Option<&'static str>,
    hub: std::marker::PhantomData<fn() -> H>,
}

#[derive(Resource)]
struct PendingScreens(std::sync::Mutex<Option<std::thread::JoinHandle<Result<GuiAssets, String>>>>);

impl<H> UiViewPlugin<H> {
    /// Screens drawn from `assets`, opening `start` first.
    pub fn new(assets: Option<GuiAssets>, start: Option<&'static str>) -> UiViewPlugin<H> {
        UiViewPlugin {
            assets: std::sync::Mutex::new(assets),
            pending: std::sync::Mutex::new(None),
            start,
            hub: std::marker::PhantomData,
        }
    }

    /// Screens whose `GuiAssets` are still loading on `handle`, opening `start`
    /// once they arrive.
    pub fn pending(
        handle: std::thread::JoinHandle<Result<GuiAssets, String>>,
        start: Option<&'static str>,
    ) -> UiViewPlugin<H> {
        UiViewPlugin {
            assets: std::sync::Mutex::new(None),
            pending: std::sync::Mutex::new(Some(handle)),
            start,
            hub: std::marker::PhantomData,
        }
    }
}

/// Built-in UI layout layers registered by client HUD plugins.
#[derive(Resource, Default, Clone, Debug)]
pub(crate) struct BuiltinUiLayers(pub(crate) Vec<ui::assets::BuiltinUiLayer>);

/// Registers a built-in UI layer on `app` and applies it immediately if `Ui`
/// assets are already loaded.
pub fn register_builtin_ui_layer(app: &mut App, layer: ui::assets::BuiltinUiLayer) {
    app.init_resource::<BuiltinUiLayers>();
    let layers = {
        let mut reg = app.world_mut().resource_mut::<BuiltinUiLayers>();
        if !reg.0.contains(&layer) {
            reg.0.push(layer);
        }
        reg.0.clone()
    };
    if let Some(mut ui) = app.world_mut().get_resource_mut::<Ui>() {
        let filtered = builtin_ui_layers_for(&ui.combat_modes, &layers);
        let Ui { assets, stack, .. } = &mut *ui;
        if let Some(assets) = assets.as_mut()
            && assets.set_builtin_ui_layers(filtered)
        {
            stack.palette = ui::paint::Palette::of_tokens(assets.tokens(), assets.game);
        }
    }
}

fn builtin_ui_layers_for(
    combat_modes: &sim::CombatModeRegistry,
    registered: &[ui::assets::BuiltinUiLayer],
) -> Vec<ui::assets::BuiltinUiLayer> {
    registered
        .iter()
        .filter(|layer| {
            combat_modes
                .entries()
                .iter()
                .any(|entry| entry.description().id == layer.mod_id)
        })
        .cloned()
        .collect()
}

fn poll_screens(
    mut commands: Commands,
    mut ui: ResMut<Ui>,
    pending: Option<ResMut<PendingScreens>>,
    builtin_layers: Option<Res<BuiltinUiLayers>>,
) {
    let Some(pending) = pending else {
        return;
    };
    let mut guard = pending
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(handle) = guard.as_ref() else {
        drop(guard);
        commands.remove_resource::<PendingScreens>();
        return;
    };
    if !handle.is_finished() {
        return;
    }
    let handle = guard.take().expect("checked above");
    drop(guard);
    commands.remove_resource::<PendingScreens>();
    match handle.join() {
        Ok(Ok(mut assets)) => {
            let registered = builtin_layers
                .as_deref()
                .map_or(&[][..], |layers| layers.0.as_slice());
            assets.set_builtin_ui_layers(builtin_ui_layers_for(&ui.combat_modes, registered));
            ui.stack.palette = ui::paint::Palette::of_tokens(assets.tokens(), assets.game);
            ui.vm.session.campaign = Some(assets.game);
            ui.assets = Some(assets);
        }
        Ok(Err(error)) => {
            warn!("the game's screens: {error}");
            warn!("the game's screens cannot be drawn (see above)");
        }
        Err(_) => {
            warn!("the game's screens thread panicked");
        }
    }
}

impl<H: crate::model_spawn::RenderHub> Plugin for UiViewPlugin<H> {
    fn build(&self, app: &mut App) {
        let mut assets = self.assets.lock().expect("the UI's assets lock").take();
        let pending = self.pending.lock().expect("the UI's pending lock").take();
        if assets.is_none() && pending.is_none() {
            warn!("the game's screens cannot be drawn (see above)");
        }
        // The menu shows the combat options of the profile of the menu's
        // game.
        let campaign = assets.as_ref().map(|assets| assets.game);
        let (run_profile, combat_modes) = app
            .world()
            .get_resource::<crate::session_flow::RunContext>()
            .map(|ctx| (ctx.loaded_profile(campaign), ctx.combat_modes.clone()))
            .unwrap_or_else(|| (None, sim::CombatModeRegistry::new()));
        let registered_layers = app
            .world()
            .get_resource::<BuiltinUiLayers>()
            .map(|layers| layers.0.clone())
            .unwrap_or_else(Vec::new);
        let mut stack = Stack::new(ui::screens::open);
        if let Some(assets) = assets.as_mut() {
            assets.set_builtin_ui_layers(builtin_ui_layers_for(&combat_modes, &registered_layers));
            stack.palette = ui::paint::Palette::of_tokens(assets.tokens(), assets.game);
        }
        let mut vm = ViewModel::default();
        let stamp = crate::build_stamp();
        vm.session.version = format!(
            "kjk {} ({})",
            stamp.version,
            &stamp.git_sha[..8.min(stamp.git_sha.len())]
        );
        // NVIDIA's DLSS licence: the SDK credited where the game names itself.
        if cfg!(dlss) {
            vm.session.version = format!("{} {}", vm.session.version, ui::strings::DLSS_CREDIT);
        }
        vm.combat = crate::combat_modes::combat_options_here(
            run_profile.as_deref(),
            &combat_modes,
            &crate::discover(),
        );
        vm.session.campaign = campaign;
        if let Some(start) = self.start
            && !stack.open(start, &vm)
        {
            warn!("no screen {start}");
        }
        let headless = app
            .world()
            .get_resource::<crate::scene::Headless>()
            .is_some_and(|headless| headless.0);
        let mut ui = Ui::new(stack, assets, vm, headless);
        ui.combat_modes = combat_modes;
        app.add_plugins((
            UiMaterialPlugin,
            UiCompositePlugin,
            crate::gui_scene::GuiScenePlugin::<H>::default(),
            crate::graphics_guard::GraphicsGuardPlugin,
        ))
        .insert_resource(ui)
        .init_resource::<crate::progress::SummaryHold>()
        .init_resource::<UiIntents>()
        .init_resource::<crate::leader_view::Picked>()
        .init_resource::<crate::leader_view::SoloAsked>()
        .init_resource::<crate::pazaak_view::WatchAsked>()
        .init_resource::<KotorHud>()
        .init_resource::<UiOpen>()
        .add_message::<MenuKeyPressed>()
        .init_resource::<Drawn>()
        .init_resource::<CampaignSwitch>();
        if let Some(pending) = pending {
            app.insert_resource(PendingScreens(std::sync::Mutex::new(Some(pending))));
        }
        app.configure_sets(Update, HudEventsDispatched.after(Stepped))
            .add_systems(
                Update,
                (
                    poll_screens,
                    requests,
                    step,
                    draw,
                    sync_switch,
                    sync_campaign_mod_inputs,
                    rest_screens,
                    rest_scene,
                    shift_scene,
                    datapad_art,
                )
                    .chain()
                    .in_set(Stepped)
                    .after(console::ConsoleQueue),
            )
            .add_systems(
                PostUpdate,
                // After the scene's camera has its place for the frame. Before
                // the renderer learns of the changed meshes and of what shows,
                // so the frame draws the layers as placed here.
                (float_layers, draw.run_if(floated), rest_screens)
                    .chain()
                    .in_set(Floated)
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::asset::AssetEventSystems)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
                    .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
            )
            .add_systems(
                PostUpdate,
                host_composite
                    .after(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            )
            .add_systems(Last, unclaimed);
    }
}

/// Whether two cameras draw to the same place: the primary window (none
/// given, or a window), or the same image.
fn same_target(a: Option<&RenderTarget>, b: Option<&RenderTarget>) -> bool {
    let image = |target: Option<&RenderTarget>| match target {
        None | Some(RenderTarget::Window(_)) => Some(None),
        Some(RenderTarget::Image(image)) => Some(Some(image.handle.id())),
        Some(_) => None,
    };
    image(a).is_some_and(|a| image(b) == Some(a))
}

/// On the window's last camera before the composite's, while it composites
/// in the composite camera's stead (`host_composite`).
#[derive(Component)]
struct CompositeHost;

/// The composite camera draws only while something shows on its layers (the
/// fight HUD's parts, a conversation's): with nothing there, it rests, and
/// the window's last active camera before it composites the screens over
/// the world after its own pass, as it would have, so the frame pays for
/// one 3D pass fewer. It takes the composite back the frame something shows.
#[allow(clippy::type_complexity)]
fn host_composite(
    mut commands: Commands,
    drawn: Res<Drawn>,
    mut cameras: Query<(
        Entity,
        &mut Camera,
        &RenderLayers,
        Option<&RenderTarget>,
        Option<&UiComposite>,
        Has<CompositeHost>,
        Has<crate::pipelines::PrewarmCamera>,
        Has<crate::pipelines::MenuPrewarmCamera>,
    )>,
    shown: Query<(&RenderLayers, &InheritedVisibility), With<Mesh3d>>,
) {
    let Some(ui) = drawn.camera else {
        return;
    };
    let Ok((_, camera, layers, target, Some(composite), _, _, _)) = cameras.get(ui) else {
        return;
    };
    let (order, target, composite) = (camera.order, target.cloned(), composite.clone());
    let busy = shown
        .iter()
        .any(|(on, visible)| visible.get() && on.intersects(layers));
    // The window's camera drawn last before it, the one it would draw over.
    let host = (!busy)
        .then(|| {
            cameras
                .iter()
                .filter(|(entity, camera, _, at, _, _, prewarm, menu_prewarm)| {
                    *entity != ui
                        && !prewarm
                        && !menu_prewarm
                        && camera.is_active
                        && camera.order < order
                        && same_target(*at, target.as_ref())
                })
                .max_by_key(|(_, camera, ..)| camera.order)
                .map(|(entity, ..)| entity)
        })
        .flatten();
    for (entity, mut camera, _, _, held, hosting, _, _) in &mut cameras {
        if entity == ui {
            let active = host.is_none();
            if camera.is_active != active {
                camera.is_active = active;
            }
        } else if Some(entity) == host {
            if !hosting || held.is_none_or(|held| held != &composite) {
                commands
                    .entity(entity)
                    .insert((composite.clone(), CompositeHost));
            }
        } else if hosting {
            commands
                .entity(entity)
                .remove::<(UiComposite, CompositeHost)>();
        }
    }
}

/// Intents nothing took this frame are dropped (a screen's action no
/// system handles yet), with a note.
fn unclaimed(mut intents: ResMut<UiIntents>) {
    for intent in intents.0.drain(..) {
        debug!(target: "ui", ?intent, "nothing took it");
    }
}

/// The list of the abilities page.
const ABILITIES: &str = "LB_ABILITY";

/// The place of the Force power of row `row` of `spells.2da` in the list of
/// the abilities page. `None` when that list is not open or lacks the power.
fn place_of_power(ui: &mut Ui, row: &str) -> Option<usize> {
    let power = crate::character::power(ui.assets.as_mut()?, row.parse().ok()?);
    let list = ui.stack.state_of(ABILITIES, &ui.vm)?.list?;
    // The list is in the order of the rows. A power of a mod therefore comes
    // after one of the game with the same name and icon.
    (list.rows.iter()).rposition(|shown| shown.text == power.name && shown.icon == power.icon)
}

/// The console's `ui` verbs: `open <screen>`, `show <layout>`, `press
/// <TAG>`, `double <LIST> <row>` (a double click on the row, from 0), `nav up|down|left|right|activate|primary|second`, `raw <KEY>`, `type <text>`, `back`, `close`,
/// `security [spike]` (`lock_view`), `use TAG open|close|talk|use`,
/// `wear TEMPLATE`, `unwear TEMPLATE` (`use_view`), `act [N]` (the use key on the target, its Nth action from
/// 0 chosen first, `target_view`), `break`,
/// `resume`, `ready`, `force` (`party_calls`), `holster`, `swap` (the
/// weapon sets, `weapon_set_view`), `report` (the report key, F12, `report`), `form ROW` (TSL's Form of that
/// `spells.2da` row, `form_view`), `portrait 2|3` (a click on
/// the HUD's second or third portrait, `leader_view`), `watch 2|3` (a
/// click on that portrait's pazaak icon, `pazaak_view`), `reply N` (the Nth
/// reply offered, from 1), `leave` (a conversation's, or watching a match's,
/// `pazaak_view`), `accept` and `end` (the host's answer
/// to the first guest asking it in) (`dialogue_view`); `status journal`,
/// `pad KIND` and `pad off` (the pad a headless run shows the prompts
/// of, `pad::ScriptedPad`); `status xp N` and `status credits N` (a status for the status summary,
/// as a script's would be, `progress`); and as the screens and keys do,
/// `save [name]`, `quicksave`, `load <id>` (`save_view`). The power wheel
/// takes `powerwheel hold`, `powerwheel point X Y`, `powerwheel step N` and
/// `powerwheel up` (`wheel_view`). Photo mode takes `photo on`, `photo off`,
/// `photo speed …`, `photo hide`, `photo step` and `photo fly …`
/// (`photo_mode`). `power ROW` chooses the Force power of that `spells.2da`
/// row in the abilities page's list.
#[allow(clippy::type_complexity)]
fn requests(
    mut ui: ResMut<Ui>,
    mut pending: ResMut<UiRequests>,
    mut intents: ResMut<UiIntents>,
    (mut shown, mut security, mut uses, mut dressing, mut acted, mut calls, mut picked, mut pinned): (
        ResMut<crate::script_screens::Shown>,
        ResMut<crate::lock_view::Asked>,
        ResMut<crate::use_view::Asked>,
        ResMut<crate::use_view::Dressing>,
        ResMut<crate::target_view::Acted>,
        ResMut<crate::party_calls::Asked>,
        ResMut<crate::leader_view::Picked>,
        ResMut<crate::target_view::Pinned>,
    ),
    (mut replies, mut called, mut watch, mut picking, mut orbit, mut told): (
        Option<ResMut<crate::dialogue_view::ReplyInput>>,
        Option<ResMut<crate::dialogue_view::Called>>,
        ResMut<crate::pazaak_view::WatchAsked>,
        ResMut<crate::scripted_input::ScriptedPlayInput>,
        Option<ResMut<crate::camera_tune::Orbit>>,
        Option<ResMut<crate::progress::Told>>,
    ),
    (mut world_pad, mut power_wheel, mut photo, mut stim): (
        ResMut<crate::pad::ScriptedPad>,
        Option<ResMut<crate::hud_api::ActionWheelState>>,
        Option<ResMut<crate::photo_mode::PhotoMode>>,
        Option<ResMut<crate::stim_fx::StimFx>>,
    ),
    (
        mut overlay,
        mut console_log,
        mut lines,
        mut report,
        mut rtwp_debug,
        mut scripted_ptr,
        mut scripted_q,
        mut _keyboard,
        mut noclip,
    ): (
        Option<ResMut<crate::console_view::Overlay>>,
        Option<ResMut<crate::console_view::ConsoleLog>>,
        Option<ResMut<console::LineRequests>>,
        Option<ResMut<crate::report::ScriptedReport>>,
        Option<ResMut<crate::hud_api::RtwpDebugRequests>>,
        Option<ResMut<crate::scripted_input::ScriptedPointer>>,
        Option<ResMut<crate::scripted_input::ScriptedInputQueue>>,
        Option<ResMut<ButtonInput<KeyCode>>>,
        Option<ResMut<crate::pad::Noclip>>,
    ),
) {
    use sim::script::dialogue::Pick;
    let _ = &mut _keyboard;
    let ui = &mut *ui;
    let mut answer = |pick: Pick| {
        if let Some(replies) = replies.as_deref_mut() {
            replies.pick = Some(pick);
        }
    };
    for request in std::mem::take(&mut pending.0) {
        let words: Vec<&str> = request.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["noclip"] => {
                if ui.sandbox_scope.is_none() {
                    ui.vm
                        .feedback
                        .push("Noclip is only available in Sandbox.".into());
                } else if let Some(state) = noclip.as_mut() {
                    state.toggle = true;
                }
            }
            #[cfg(feature = "probes")]
            ["physical", edge @ ("down" | "up"), name] => {
                let key = match *name {
                    "F8" => Some(KeyCode::F8),
                    "F6" => Some(KeyCode::F6),
                    "ControlLeft" => Some(KeyCode::ControlLeft),
                    "Q" => Some(KeyCode::KeyQ),
                    "N" => Some(KeyCode::KeyN),
                    "Space" => Some(KeyCode::Space),
                    "E" => Some(KeyCode::KeyE),
                    "W" => Some(KeyCode::KeyW),
                    "A" => Some(KeyCode::KeyA),
                    "S" => Some(KeyCode::KeyS),
                    "D" => Some(KeyCode::KeyD),
                    _ => None,
                };
                if let (Some(key), Some(keyboard)) = (key, _keyboard.as_mut()) {
                    if *edge == "down" {
                        keyboard.press(key);
                    } else {
                        keyboard.release(key);
                    }
                }
            }
            ["open", name] => {
                if !ui.stack.open(name, &ui.vm) {
                    warn!(target: "console", "ui: no screen {name}");
                }
            }
            ["show", layout] => ui
                .stack
                .push(Box::new(ui::screens::Layout(layout.to_string()))),
            // docs/UI-CATALOGUE.md, "Captures of play".
            ["capture", name, folder @ ..] => {
                let folder =
                    (!folder.is_empty()).then(|| std::path::PathBuf::from(folder.join(" ")));
                let window = [ui.floating.window.0, ui.floating.window.1];
                let game = ui
                    .assets
                    .as_ref()
                    .map_or(vfs::Game::Kotor1, |assets| assets.game);
                let screens: Vec<String> = (ui.stack.screens())
                    .map(|screen| screen.0.to_string())
                    .collect();
                let capture =
                    ui::catalogue::Capture::of(&ui.vm, game, window, ui.scale_factor, &screens);
                let written = (ui.assets.as_ref().and_then(GuiAssets::talk))
                    .ok_or("no talk table to name the game's words by".to_string())
                    .and_then(|tlk| {
                        let talk = ui::catalogue::TalkTable::new(tlk);
                        let folder = ui::catalogue::capture_folder(folder.as_deref())?;
                        ui::catalogue::write_capture(&folder, name, &capture, &talk)
                    });
                match written {
                    Ok(path) => info!(target: "console", "ui capture: {}", path.display()),
                    Err(why) => warn!(target: "console", "ui capture: {why}"),
                }
            }
            ["press", tag] => press(&mut ui.stack, tag, None),
            ["press", tag, after] => press(&mut ui.stack, tag, Some(after)),
            ["double", tag, row] => match row.parse() {
                Ok(row) => ui.stack.double(tag, row),
                Err(_) => warn!(target: "console", "ui double: {row} is not a row's number"),
            },
            ["power", row] => match place_of_power(ui, row) {
                Some(place) => ui.stack.click_row(ABILITIES, place),
                None => {
                    warn!(target: "console", "ui power: the list of Force powers is not open, or it has no power of the row {row}");
                }
            },
            ["close"] => ui.stack.pop(),
            ["key" | "wheel" | "look" | "stick", ..] => {
                if !picking.script(&words) {
                    warn!(target: "console", "ui: {words:?} is no key, wheel or look request");
                }
            }
            ["powerwheel", ..] => {
                if let Some(wheel) = power_wheel.as_deref_mut() {
                    wheel
                        .scripted_commands
                        .push(words.iter().map(|word| (*word).to_string()).collect());
                } else {
                    warn!(target: "console", "ui: {words:?} is no power wheel request");
                }
            }
            ["stim", what @ ..] => {
                if !stim.as_deref_mut().is_some_and(|stim| stim.script(what)) {
                    warn!(target: "console", "ui stim: {what:?} is no medpac and stim effect request");
                }
            }
            ["camera", what @ ..] => {
                if !orbit.as_deref_mut().is_some_and(|orbit| orbit.script(what)) {
                    warn!(target: "console", "ui camera: {what:?} is no orbit or zoom request");
                }
            }
            ["photo", what @ ..] => {
                if !photo.as_deref_mut().is_some_and(|photo| photo.script(what)) {
                    warn!(target: "console", "ui photo: {what:?} is no photo mode request");
                }
            }
            ["console", what @ ..] => {
                let done = match (overlay.as_deref_mut(), console_log.as_deref_mut()) {
                    (Some(overlay), Some(log)) => {
                        crate::console_view::script(what, overlay, log, lines.as_deref_mut())
                    }
                    _ => false,
                };
                if !done {
                    warn!(target: "console", "ui console: {what:?} is not open, close, type, paste or key")
                }
            }
            ["script", what @ ..] => match crate::script_screens::parse(what) {
                Some(screen) => shown.0.push(screen),
                None => warn!(target: "console", "ui script: {what:?} is not a script's screen"),
            },
            [
                "nav" | "type" | "back" | "pointer" | "click" | "raw" | "down" | "drag" | "up"
                | "turn",
                ..,
            ] => {
                ui.scripted.push(request);
            }
            ["security"] => security.0.push(None),
            ["security", spike] => security.0.push(Some(spike.to_string())),
            ["act"] => acted.0 = true,
            ["hotkey", name]
                if *name == HIDE_INTERFACE
                    || HOTKEYS.iter().any(|(_, _, screen)| screen == name) =>
            {
                ui.hotkeys.push(name.to_string());
            }
            ["pad", "off"] => world_pad.0 = None,
            ["pad", kind] => match crate::pad::PadKind::named(kind) {
                Some(kind) => world_pad.0 = Some(kind),
                None => {
                    warn!(target: "console", "ui pad: {kind} is not xbox, playstation, nintendo, deck or off")
                }
            },
            ["target"] => pinned.0 = None,
            ["target", tag] => pinned.0 = Some(tag.to_string()),
            ["act", chosen] => match chosen.parse() {
                Ok(chosen) => *acted = crate::target_view::Acted(true, Some(chosen)),
                Err(_) => warn!(target: "console", "ui act: {chosen} is not an action's number"),
            },
            ["use", tag, word] => match crate::use_view::verb(word) {
                Some(verb) => uses.0.push((tag.to_string(), verb)),
                None => warn!(target: "console", "ui use: {word} is not open, close, talk or use"),
            },
            [verb @ ("wear" | "unwear"), template, on @ ..] if on.len() <= 1 => dressing.0.push((
                template.to_ascii_lowercase(),
                *verb == "wear",
                on.first().map(|tag| tag.to_string()),
            )),
            // A setting changed as the options screens change it
            // (`ui set display.size 800x600`).
            ["status", what @ ..] => {
                let kind = match what {
                    ["journal"] => Some(sim::StatusKind::Journal),
                    ["xp", n] => n.parse().ok().map(sim::StatusKind::Xp),
                    ["credits", n] => n.parse().ok().map(sim::StatusKind::Credits),
                    ["light"] => Some(sim::StatusKind::Alignment { light: true }),
                    ["dark"] => Some(sim::StatusKind::Alignment { light: false }),
                    ["received", item] => Some(sim::StatusKind::Received(item.to_string())),
                    ["lost"] => Some(sim::StatusKind::Lost),
                    _ => None,
                };
                match (kind, told.as_deref_mut()) {
                    (Some(kind), Some(told)) => told.statuses.push(kind),
                    _ => {
                        warn!(target: "console", "ui status: {what:?} is not journal, xp N, credits N, light, dark, received ITEM or lost")
                    }
                }
            }
            ["datapad", template] => match told.as_deref_mut() {
                Some(told) => told.datapads.push(template.to_string()),
                None => warn!(target: "console", "ui datapad: no summary to tell"),
            },
            ["set", key, value] => intents
                .0
                .push(Intent::Setting(key.to_string(), value.to_string())),
            ["save", name @ ..] => intents.0.push(Intent::Save {
                slot: None,
                name: name.join(" "),
            }),
            ["reload"] => intents.0.push(Intent::ReloadLatest),
            ["quicksave"] => intents.0.push(Intent::Save {
                slot: Some(crate::save_view::quick_id(ui).into()),
                name: crate::save_view::QUICK_NAME.into(),
            }),
            ["load", id] => intents
                .0
                .push(Intent::Session(ui::intent::SessionIntent::Solo {
                    save: Some(id.to_string()),
                    character: None,
                    campaign: None,
                })),
            ["break"] => calls.0.push(sim::action::Action::Break),
            ["resume"] => calls.0.push(sim::action::Action::Resume),
            ["ready"] => calls.0.push(sim::action::Action::Ready),
            ["force"] => calls.0.push(sim::action::Action::Force),
            ["holster"] => calls.0.push(sim::action::Action::Holster),
            ["swap"] => calls.0.push(sim::action::Action::SwitchWeapons),
            ["report"] => match report.as_deref_mut() {
                Some(report) => report.0 = true,
                None => warn!(target: "console", "ui report: this run makes no reports"),
            },
            ["debug", "rtwp", cmd] => {
                if let Some(req) = rtwp_debug.as_deref_mut() {
                    req.0.push((*cmd).to_string());
                }
            }
            words @ (["cursor", ..] | ["mouse", ..] | ["keys", ..]) => {
                if let (Some(ptr), Some(q)) =
                    (scripted_ptr.as_deref_mut(), scripted_q.as_deref_mut())
                    && !crate::scripted_input::handle_ui_words(words, ptr, q, &mut picking)
                {
                    warn!(target: "console", "ui: invalid scripted input {words:?}");
                }
            }
            ["solo", on @ ("on" | "off")] => calls.0.push(sim::action::Action::Solo(*on == "on")),
            ["form", row] => match row.parse() {
                Ok(row) => calls.0.push(sim::action::Action::Form(row)),
                Err(_) => warn!(target: "console", "ui form: {row} is not a spells.2da row"),
            },
            ["portrait", n @ ("2" | "3")] => picked.0 = member(&ui.vm, n),
            ["reply", n] => match n.parse::<u8>() {
                Ok(n @ 1..=30) => answer(Pick::Reply(n - 1)),
                _ => warn!(target: "console", "ui reply: {n} is not a reply's number"),
            },
            ["watch", n @ ("2" | "3")] => watch.icon = member(&ui.vm, n),
            ["leave"] => {
                answer(Pick::Leave);
                watch.leave = true;
            }
            [word @ ("accept" | "end")] => {
                if let Some(called) = called.as_deref_mut() {
                    called.0 = Some(*word == "accept");
                }
            }
            other => warn!(target: "console", "ui: {other:?} is not a ui request"),
        }
    }
}

/// The console's `ui press TAG [AFTER]`: `tag` pressed on the top screen
/// next frame, or after the time `after` names, such as 300ms.
pub(crate) fn press(stack: &mut ui::screen::Stack, tag: &str, after: Option<&str>) {
    let kept = match after.map(|after| (after, seconds(after))) {
        None => stack.press(tag),
        Some((_, Some(seconds))) => stack.press_after(tag, seconds),
        Some((after, None)) => {
            warn!(target: "console", "ui press: {after} is not a time like 300ms");
            return;
        }
    };
    if !kept {
        warn!(target: "console", "ui press {tag}: no menu is open, so the press is dropped");
    }
}

/// A time such as `300ms` or `1.5s`, in seconds.
pub(crate) fn seconds(word: &str) -> Option<f32> {
    let (number, scale) = match word.strip_suffix("ms") {
        Some(number) => (number, 0.001),
        None => (word.strip_suffix('s')?, 1.0),
    };
    let value: f32 = number.parse().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value * scale)
}

/// The body of the HUD's `n`th portrait (`MemberView::id`), as the
/// console's `ui portrait` and `ui watch` name it.
fn member(vm: &ui::vm::ViewModel, n: &str) -> Option<u32> {
    let place = n.parse::<usize>().ok()?.checked_sub(1)?;
    Some(vm.party.get(place)?.id)
}

/// The console's `ui nav`, `ui type`, `ui back`, `ui pointer X Y`, `ui
/// click X Y` (window pixels) and `ui raw KEY` (a key pressed by name, as
/// `KeyH` or `Digit3`), put into this frame's input. `ui nav primary` is a
/// controller's X and `ui nav second` its Y. A scripted
/// pointer is there for its frame only, as a real one that moved and left.
///
/// `ui down X Y` presses the main button there and holds it down, `ui drag X
/// Y` moves the held pointer, and `ui up X Y` lets the button go there. The
/// pointer stays where the button is held, frame after frame, until `ui up`
/// (`held`), so a drag can be pictured halfway.
///
/// `ui turn X` pushes the right stick sideways, from -1 (left) to 1
/// (right), frame after frame until `ui turn 0` (`turn`).
pub(crate) fn console_input(
    pending: &[Vec<String>],
    input: &mut ui::input::UiInput,
    (held, turn): (&mut Option<[f32; 2]>, &mut f32),
) {
    use ui::input::Key;
    for words in pending {
        if let [verb, x] = words.as_slice()
            && verb == "turn"
            && let Ok(x) = x.parse::<f32>()
            && x.is_finite()
        {
            *turn = x.clamp(-1.0, 1.0);
        }
    }
    if *turn != 0.0 {
        input.turn = *turn;
    }
    if let Some(at) = *held {
        input.pointer = Some(at);
        input.held = true;
    }
    let (keys, text) = (&mut input.keys, &mut input.text);
    for words in pending {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        if let [verb @ ("pointer" | "click" | "down" | "drag" | "up"), x, y] = words.as_slice()
            && let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>())
        {
            input.pointer = Some([x, y]);
            input.moved = true;
            input.click |= matches!(*verb, "click" | "down");
            *held = match *verb {
                "down" | "drag" => Some([x, y]),
                "up" => None,
                _ => *held,
            };
            input.held = held.is_some();
            continue;
        }
        match words.as_slice() {
            ["nav", "up"] => keys.push(Key::Up),
            ["nav", "down"] => keys.push(Key::Down),
            ["nav", "left"] => keys.push(Key::Left),
            ["nav", "right"] => keys.push(Key::Right),
            ["nav", "activate"] => keys.push(Key::Activate),
            ["nav", "primary"] => keys.push(Key::Primary),
            ["nav", "second"] => keys.push(Key::Second),
            ["nav", "third"] => keys.push(Key::Third),
            ["nav", "selectall"] => keys.push(Key::SelectAll),
            ["raw", key] => input.raw.push(key.to_string()),
            ["back"] => keys.push(Key::Back),
            ["type", rest @ ..] => text.push_str(&rest.join(" ")),
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn step(
    mut ui: ResMut<Ui>,
    (keys, mouse): Buttons,
    (mut typed, mut wheel): (MessageReader<KeyboardInput>, MessageReader<MouseWheel>),
    gamepads: crate::pad::Pads,
    (pad_map, key_map): (
        Option<Res<crate::pad::PadMap>>,
        Option<Res<crate::settings::KeyMap>>,
    ),
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<&Camera, With<UiCamera>>,
    time: Res<Time>,
    (mut held, mut last, mut sized, reading): (
        Local<Held>,
        Local<Option<Vec2>>,
        Local<Option<(Vec2, f32)>>,
        Option<Res<crate::input_devices::Reading>>,
    ),
    (mut intents, mut open, mut states, mut kotor_hud, mut switch): (
        ResMut<UiIntents>,
        ResMut<UiOpen>,
        ResMut<console::States>,
        ResMut<KotorHud>,
        ResMut<CampaignSwitch>,
    ),
    (mut exit, mut facts, replies, mut hold, headless, scenes, scripted_ptr): (
        MessageWriter<AppExit>,
        ResMut<console::DumpFacts>,
        Option<Res<crate::dialogue_view::ReplyInput>>,
        ResMut<crate::progress::SummaryHold>,
        Option<Res<crate::scene::Headless>>,
        Option<Res<crate::gui_scene::GuiScenes>>,
        Option<Res<crate::scripted_input::ScriptedPointer>>,
    ),
    mut heard: Option<ResMut<crate::ui_sounds::Heard>>,
    mut last_hud_hover: Local<Option<String>>,
    (presented, actions, screens, mut menu_key): InGame,
    (
        showing,
        splash,
        cursors,
        (mut picked, mut watch, mut solo, mut hud_events),
        classic_dispatch,
    ): HudPointer,
) {
    let mut acted = classic_dispatch;
    let top = ui.stack.top().map(|screen| screen.0);
    crate::crash::note(|crumbs| {
        if crumbs.screen.as_deref() != top {
            crumbs.screen = top.map(str::to_owned);
        }
    });
    // A movie or the startup splash over the screens takes the keys and the
    // pointer, and so does the main menu held back until its 3D view is
    // drawn (`gui_scene`). The console takes them too, and a pad's buttons
    // with them, while it is open (`console_view`).
    let movie = showing.is_some_and(|showing| showing.0) || splash.is_some_and(|splash| splash.0);
    let console = ui.vm.console.is_some();
    let blind = movie || console || scenes.is_some_and(|scenes| scenes.holding());
    let (keys, mouse) = if blind { (None, None) } else { (keys, mouse) };
    let window = windows.iter().next();
    let camera = cameras.iter().next();
    let size = camera
        .and_then(Camera::logical_viewport_size)
        .or_else(|| window.map(|window| Vec2::new(window.width(), window.height())))
        .unwrap_or(Vec2::new(1280.0, 720.0));
    // The display's physical pixels to each logical one: KOTOR 2 sizes its
    // text and borders in physical pixels (`ui::draw::Sizing::physical`).
    let scale_factor = camera
        .and_then(|camera| {
            let physical = camera.physical_viewport_size()?;
            Some(physical.x as f32 / camera.logical_viewport_size()?.x.max(1.0))
        })
        .or_else(|| window.map(Window::scale_factor))
        .unwrap_or(1.0);
    // A minimized window is 0 by 0 pixels. The screens are then laid out at
    // the last size the window had, not at 0 by 0 with a scale of 0.
    let (size, scale_factor) = match *sized {
        Some(kept) if size.x < 1.0 || size.y < 1.0 || scale_factor <= 0.0 => kept,
        _ => *sized.insert((size, scale_factor)),
    };
    let picker = crate::settings::Action::SandboxPicker;
    let key_map = key_map
        .as_deref()
        .unwrap_or(crate::settings::KeyMap::defaults());
    let picker_pad = pad_map.as_deref().unwrap_or(crate::pad::PadMap::defaults());
    let god = crate::settings::Action::SandboxGod;
    let hint = |action| match actions.as_deref().map(|a| a.device) {
        Some(crate::pad::Device::Pad(kind)) => {
            picker_pad.chord(action).map(|chord| kind.chord(chord))
        }
        _ => key_map.binding(action).map(|binding| {
            let name = binding.name();
            name.split('+')
                .map(|key| {
                    key.strip_prefix("Key")
                        .filter(|letter| letter.len() == 1)
                        .unwrap_or(key)
                })
                .collect::<Vec<_>>()
                .join("+")
        }),
    };
    ui.vm.sandbox.game = ui.sandbox_scope;
    ui.vm.sandbox.picker_hint = ui.sandbox_scope.and_then(|_| hint(picker));
    ui.vm.sandbox.god_hint = ui.sandbox_scope.and_then(|_| hint(god));
    let (picker_pressed, god_pressed, picker_held) =
        if ui.sandbox_scope.is_some() && !blind && presented.is_some() {
            let bindings = key_map.read(keys.as_deref(), mouse.as_deref());
            let pressed = |action| {
                bindings.iter().any(|(a, _, down)| *a == action && *down)
                    || picker_pad.chord(action).is_some_and(|chord| {
                        gamepads.iter().any(|(_, pad, _)| {
                            crate::settings::ModPadMap::chord_just_pressed_with_modifier(
                                chord,
                                pad,
                                picker_pad.modifier(),
                            )
                        })
                    })
            };
            (
                pressed(picker),
                pressed(god),
                bindings.iter().any(|(a, held, _)| *a == picker && *held),
            )
        } else {
            (false, false, false)
        };
    if god_pressed && !ui.stack.is_open() {
        intents.0.push(Intent::SandboxToggleGod);
    }
    let picker_open = ui.stack.top().is_some_and(|s| s.0 == "sandbox_spawn");
    if !picker_open || ui.stack.typing() {
        ui.picker_down = None;
    }
    if picker_pressed && !ui.stack.typing() {
        if picker_open {
            ui.picker_down = None;
            ui.stack.close("sandbox_spawn");
        } else if !ui.stack.is_open() {
            ui.picker_down = picker_held.then(|| time.elapsed());
            let view = &mut *ui;
            view.stack.open("sandbox_spawn", &view.vm);
        }
    } else if !picker_held
        && let Some(start) = ui.picker_down.take()
        && time.elapsed().saturating_sub(start) >= std::time::Duration::from_millis(220)
    {
        ui.stack.close("sandbox_spawn");
    }
    // KOTOR 2's status summary waiting for its OK, shown over play: it
    // takes the keys, the pads and the pointer (`summary_input`).
    let talking = replies.as_ref().is_some_and(|replies| replies.active);
    let (minigame, faded) = presented.as_ref().map_or((false, false), |presented| {
        (
            presented.0.current().minigame.is_some(),
            crate::fade_view::covered(&presented.0) > 0.0,
        )
    });
    let waiting = presented.is_some()
        && !movie
        && !talking
        && !minigame
        && !faded
        && !ui.stack.is_open()
        && ui.vm.summaries.iter().any(|view| view.ok.is_some());
    // A movie takes the pads too; B is Back only on a screen (in play it
    // crouches), and LB's Start is the quick save.
    let pads = (!blind).then_some((&gamepads, ui.stack.is_open() || waiting));
    let mut input = gather(
        keys.as_deref(),
        mouse.as_deref(),
        &mut typed,
        &mut wheel,
        pads,
        pad_map.as_deref(),
        window,
        size,
        time.delta_secs(),
        &mut held,
        &mut last,
        (reading.as_deref().copied()).unwrap_or(crate::input_devices::Reading::ALL),
    );
    // The held main menu takes no typed key either (Enter on Solo).
    if blind && !movie {
        input = ui::input::UiInput {
            window: input.window,
            dt: input.dt,
            ..ui::input::UiInput::default()
        };
    }
    // The Escape that skips a movie is the movie's (`movie_view`, which
    // runs after this). It neither opens kjk's menu nor asks for the
    // game's. Back is removed for every screen while a movie or the startup
    // splash plays, not only for play, so a screen that is open at that
    // moment does not get Back either. This holds with or without
    // `InGameScreens`, so in kjk's own game too the Escape that skips a
    // movie no longer opens the menu behind it.
    if movie {
        input.keys.retain(|key| *key != ui::input::Key::Back);
    }
    input.scale_factor = scale_factor;
    let scripted_free = headless.as_deref().is_some_and(|h| h.0)
        && scripted_ptr
            .as_deref()
            .is_some_and(|p| p.resolved.is_some());
    if scripted_free && input.pointer.is_none() {
        input.pointer = scripted_ptr.as_deref().and_then(|p| p.resolved);
    }
    let ui = &mut *ui;
    if let Some(target) = switch.captured.take() {
        crate::screens::set_campaign(ui, target);
        switch.active = Some(Transition::for_campaign(target));
    } else if let Some(active) = &mut switch.active {
        // Clamp dt so first-switch texture/mipmap upload cannot eat the whole
        // transition in a single frame.
        active.elapsed += time.delta_secs().min(0.05);
        if active.elapsed >= active.duration {
            switch.active = None;
        }
    }
    ui.scale_factor = scale_factor;
    console_input(
        &std::mem::take(&mut ui.scripted),
        &mut input,
        (&mut ui.scripted_hold, &mut ui.scripted_turn),
    );
    ui.summary_hover = false;
    if waiting {
        summary_input(ui, &mut input);
    }
    // The summary's OK held in a window holds the world too (`sim_host`).
    hold.0 = waiting && !headless.is_some_and(|headless| headless.0);
    // Photo mode takes play's keys, and Escape and a pad's Menu leave it
    // or take a screenshot instead of opening the menu.
    let photo = ui.photo.is_some();
    if photo {
        input.keys.retain(|key| *key != ui::input::Key::Back);
    } else if presented.is_some() {
        let menu_asked = play_keys(
            ui,
            &mut input,
            actions
                .as_deref()
                .filter(|_| !movie && !waiting && !console),
            screens.as_deref(),
        );
        if menu_asked {
            menu_key.write(MenuKeyPressed);
        }
    }
    ui.stack.veil_world = presented.is_some() && !ui.stack.live_overlay();
    // The screens that the setting leaves out. The list is compared in
    // place and rebuilt only when it differs.
    let shut = || shut_screens(screens.as_deref());
    if !shut().eq(ui.vm.shut_screens.iter().map(String::as_str)) {
        ui.vm.shut_screens = shut().map(str::to_string).collect();
    }
    ui.pressed = !input.keys.is_empty()
        || !input.raw.is_empty()
        || !input.text.is_empty()
        || input.click
        || input.held
        || input.wheel != 0.0;
    if let Some(presented) = presented.as_deref() {
        let snap = presented.0.current();
        let hud = ui.vm.hud.clone();
        let target = ui.vm.target.clone();
        ui.vm.bus.populate_core(
            hud.as_ref(),
            target.as_ref(),
            snap.in_combat,
            snap.paused_by.is_some(),
        );
    }
    let frame = match &mut ui.assets {
        Some(assets) => ui.stack.step(assets, &ui.vm, &input),
        None => Default::default(),
    };
    for why in &frame.refusals {
        // A layout that does not load closes its screen unseen (a TSL
        // galaxy map once did, its console then doing nothing).
        if why.starts_with("layout ") {
            warn!(target: "ui", "refused: {why}");
        } else {
            debug!(target: "ui", "refused: {why}");
        }
    }
    if let Some(ref mut heard) = heard {
        heard.0.extend(frame.sounds.iter().copied());
    }
    for intent in frame.intents {
        match intent {
            Intent::Quit => {
                exit.write(AppExit::Success);
            }
            Intent::View(member) => ui.vm.viewed = member,
            Intent::Campaign(campaign) => {
                let on_menu = ui.stack.top().is_some_and(|screen| screen.0 == "main_menu");
                let changing = ui
                    .assets
                    .as_ref()
                    .is_some_and(|assets| assets.game != campaign);
                if on_menu && changing {
                    switch.waiting = Some(campaign);
                } else {
                    switch.waiting = None;
                    switch.captured = None;
                    switch.active = None;
                    crate::screens::set_campaign(ui, campaign);
                }
            }
            other => intents.0.push(other),
        }
    }
    if facts.wanted() {
        facts.0.insert(
            "ui".into(),
            serde_json::json!({
                "screens": ui.stack.screens().map(|screen| screen.0).collect::<Vec<_>>(),
                "focused": ui.stack.focused(),
                "quads": frame.layers.iter().map(|layer| layer.quads.len()).collect::<Vec<_>>(),
                "refusals": frame.refusals,
                "window": [size.x, size.y],
                "scale_factor": scale_factor,
                "hud_hidden": ui.hud_hidden,
                "sandbox_picker": ui.stack.top().filter(|screen| screen.0 == "sandbox_spawn").map(|_| {
                    ["LBL_PLANETNAME", "LBL_NPC_VARIANT", "LBL_NPC_APPEARANCE", "BTN_NPC_FACTION",
                     "BTN_NPC_AI", "BTN_NPC_TARGET", "LBL_NPC_LEVEL_HEALTH", "LBL_NPC_FORCE_FEATS"].into_iter().map(|tag| {
                        ui.stack.text_of(tag, &ui.vm).map(|text| String::from_utf8_lossy(&text).into_owned())
                    }).collect::<Vec<_>>()
                }),
                "covers_world": ui.stack.covers_world(),
                "combat_debug": ui.vm.arena_panel.is_some(),
                "sandbox_god": ui.vm.sandbox.god,
                "sandbox_god_hint": ui.vm.sandbox.god_hint,
                "sandbox_picker_hint": ui.vm.sandbox.picker_hint,
                "map_picture": ui.vm.map.as_ref().and_then(|map| map.picture.as_ref()),
                "sandbox_characters": ui.stack.has("sandbox_character").then(|| ui.vm.sandbox.characters.iter().map(|save| &save.label).collect::<Vec<_>>()),
                "sandbox_weapon_lists": ui.stack.has("sandbox_spawn").then(|| {
                    ["LB_NPC_WEAPONS", "LB_NPC_MAIN_HAND", "LB_NPC_OFF_HAND"].into_iter().filter_map(|tag| {
                        let list = ui.stack.state_of(tag, &ui.vm)?.list?;
                        Some((tag, list.rows.into_iter().map(|row| {
                            serde_json::json!([String::from_utf8_lossy(&row.text), row.icon])
                        }).collect::<Vec<_>>()))
                    }).collect::<std::collections::BTreeMap<_, _>>()
                }),
                "sandbox_weapon_colours": ui.stack.has("sandbox_spawn").then(|| {
                    ["LBL_NPC_SINGLE_COLOUR", "LBL_NPC_MAIN_COLOUR", "LBL_NPC_OFF_COLOUR"].map(|tag| {
                        ui.stack.state_of(tag, &ui.vm).filter(|state| !state.hidden)
                            .and_then(|state| state.text).map(|text| String::from_utf8_lossy(&text).into_owned())
                    })
                }),
                "sandbox_roster_view": ui.stack.top().filter(|screen| screen.0 == "sandbox_spawn").and_then(|_| ui.stack.list_at("LB_GAMES")),
                "sandbox_roster": ui.stack.has("sandbox_spawn").then(|| {
                    ui.vm.sandbox.npcs.iter().map(|npc| serde_json::json!({
                        "name": npc.name,
                        "template": fmt_odyssey::resref_of(&npc.template),
                        "source_module": fmt_odyssey::module_of(&npc.template),
                        "loadout": npc.loadout,
                        "combat": npc.combat_key,
                        "appearance": npc.portrait,
                        "weapons": npc.weapons,
                    })).collect::<Vec<_>>()
                }),
            }),
        );
    }
    let mut layers = frame.layers;
    let mut page_fading_over_datapad = frame.over;
    let mut layer_roles = vec![ui::over_play::LayerRole::Screen; layers.len()];
    // The floating target block holds its place under a free pointer
    // (`hud::FloatHold`).
    let spawn_overlay = ui.stack.live_overlay();
    let free = spawn_overlay
        || cursors.iter().next().is_some_and(|cursor| cursor.visible)
        || scripted_free;
    ui.over.hud.float.tick(time.delta_secs());
    ui.float_pointer = input.pointer.filter(|_| free);
    let window = (size.x, size.y);
    ui.floating.window = window;
    let mut composed = ui::over_play::Composed::default();
    if presented.is_some() {
        let screens = ui.stack.screens().zip(ui.stack.layouts());
        let mut screens: Vec<_> = (screens.zip(std::mem::take(&mut layers)))
            .map(|((screen, layout), list)| ui::over_play::Shown {
                role: ui::over_play::LayerRole::Screen,
                screen: screen.0.to_string(),
                layout: layout.to_string(),
                list,
            })
            .collect();
        screens.extend(
            page_fading_over_datapad
                .take()
                .map(|list| ui::over_play::Shown {
                    role: ui::over_play::LayerRole::Screen,
                    screen: PAGE_FADING.into(),
                    layout: String::new(),
                    list,
                }),
        );
        let corner = ui.corner_notices();
        let hover_pointer = ui
            .float_pointer
            .filter(|_| !ui.stack.is_open() && !talking && !minigame && !faded);
        let Ui {
            over,
            assets,
            vm,
            stack,
            scale_factor,
            settings_revision,
            floating,
            photo,
            hud_hidden,
            ..
        } = &mut *ui;
        if let Some(assets) = assets.as_mut() {
            over.hud.set_hover(assets, vm, window, hover_pointer);
        }
        let now_hover = over.hud.hovered().map(str::to_owned);
        if now_hover != *last_hud_hover {
            if now_hover.is_some()
                && let Some(heard) = heard.as_deref_mut()
            {
                heard.0.push(ui::intent::GuiSound::Entered);
            }
            *last_hud_hover = now_hover;
        }
        let state = ui::over_play::PlayState {
            talking,
            minigame,
            faded,
            // The HUD hides behind a docked menu, as behind any menu, until
            // it fades in as the datapad leaves for play.
            hidden: *hud_hidden
                || stack.docked_width(window).is_some()
                    && stack.motion().is_none_or(|motion| motion.hud <= 0.0),
            photo: photo.as_ref(),
            corner,
            clock: stack.clock(),
            floating: Some(ui::over_play::Floating {
                block: floating.block.as_ref(),
                words: floating.words.as_ref(),
            }),
        };
        if let Some(mut frame) = drawing((assets, vm, stack), (*scale_factor, *settings_revision)) {
            composed = over.compose(&mut frame, window, state, screens);
        }
        if let Some(hud) = stack.motion().map(|motion| motion.hud) {
            for layer in composed
                .layers
                .iter_mut()
                .filter(|layer| layer.screen == ui::over_play::HUD_LAYER)
            {
                ui::motion::fade(&mut layer.list, hud);
            }
        }
        layer_roles.clear();
        for shown in composed.layers.drain(..) {
            layer_roles.push(shown.role);
            layers.push(shown.list);
        }
    }
    if let Some(fading) = page_fading_over_datapad {
        layer_roles.push(ui::over_play::LayerRole::Screen);
        layers.push(fading);
    }
    kotor_hud.0 = composed.hud;
    ui.floating.block_at = composed.block_at;
    ui.floating.shown = composed.hud_shown;
    ui.summary_ok = composed.ok;
    // A click on a companion's portrait, the pointer free (in play the
    // mouse looks, the cursor held); on its pazaak icon, watching its
    // player's match instead; on the minimap, the map page; on the solo
    // mode button, the end of solo mode. A hidden HUD takes no click.
    let accepts_hud_click =
        !ui.stack.is_open() || (spawn_overlay && ui.stack.under_pointer(&ui.vm, &input).is_none());
    // A right click or a wheel turn on a HUD control with `on_right_click`,
    // `on_wheel_up` or `on_wheel_down` (UI Data Bus v2) goes the same way.
    hud_events.captured = false;
    let pointing = input
        .pointer
        .filter(|_| free && composed.hud_shown && accepts_hud_click);
    if let Some(point) = pointing {
        let right = mouse
            .as_deref()
            .is_some_and(|mouse| mouse.just_pressed(MouseButton::Right));
        let events = [
            (input.click, ui::bus::UiEventKind::Click),
            (right, ui::bus::UiEventKind::RightClick),
            (input.wheel > 0.0, ui::bus::UiEventKind::WheelUp),
            (input.wheel < 0.0, ui::bus::UiEventKind::WheelDown),
        ];
        for (_, kind) in events.into_iter().filter(|(on, _)| *on) {
            let Some(assets) = ui.assets.as_mut() else {
                break;
            };
            let Some(click) = ui.over.event(assets, &ui.vm, window, point, kind) else {
                continue;
            };
            let hud_sound = match &click {
                ui::hud_layer::Click::TargetAction(_) => ui::intent::GuiSound::ActionMenuUse,
                ui::hud_layer::Click::View { input_id, .. } => match (kind, input_id.as_str()) {
                    (ui::bus::UiEventKind::Click, "rtwp_target_slot" | "rtwp_action_slot") => {
                        ui::intent::GuiSound::ActionMenuUse
                    }
                    _ => ui::intent::GuiSound::Clicked,
                },
                ui::hud_layer::Click::Solo
                | ui::hud_layer::Click::Hud(
                    ui::bus::HudAction::Pause
                    | ui::bus::HudAction::Solo
                    | ui::bus::HudAction::Stealth,
                ) => ui::intent::GuiSound::Check,
                _ => ui::intent::GuiSound::Clicked,
            };
            // A HUD button for a screen the setting leaves out opens nothing
            // and makes no sound. The options button with kjk's menu left
            // out asks for the game's own menu instead, once per click,
            // with the click's sound.
            let decided = hud_click(screens.as_deref(), &click);
            if decided == HudClick::Silent {
                continue;
            }
            if let Some(heard) = heard.as_deref_mut() {
                heard.0.push(hud_sound);
            }
            if ui.stack.has("sandbox_spawn") {
                if matches!(click, ui::hud_layer::Click::SandboxSpawn)
                    && ui.stack.top().is_some_and(|s| s.0 == "sandbox_spawn")
                {
                    ui.stack.close("sandbox_spawn");
                }
                continue;
            }
            match decided {
                HudClick::AskMenu => {
                    menu_key.write(MenuKeyPressed);
                    continue;
                }
                HudClick::Open(screen) => {
                    ui.stack.open(&screen, &ui.vm);
                    continue;
                }
                HudClick::Silent | HudClick::Other => {}
            }
            match click {
                ui::hud_layer::Click::Watch(id) => watch.icon = Some(id),
                ui::hud_layer::Click::Portrait(id) => picked.0 = Some(id),
                ui::hud_layer::Click::Solo => solo.0 = true,
                ui::hud_layer::Click::SandboxSpawn => {
                    if !ui.stack.is_open() {
                        ui.stack.open("sandbox_spawn", &ui.vm);
                    }
                }
                // Opened above (`hud_click`).
                ui::hud_layer::Click::Map
                | ui::hud_layer::Click::Hud(
                    ui::bus::HudAction::Minimap | ui::bus::HudAction::Open(_),
                ) => {}
                ui::hud_layer::Click::Hud(ui::bus::HudAction::Lead(slot)) => {
                    picked.0 = ui.vm.party.get(usize::from(slot)).map(|member| member.id);
                }
                ui::hud_layer::Click::Hud(action) => hud_events.hud.push(action),
                ui::hud_layer::Click::TargetAction(slot) => {
                    if let Some(acted) = acted.as_deref_mut() {
                        acted.0 = true;
                        acted.1 = Some(slot);
                    }
                }
                ui::hud_layer::Click::View { input_id, arg } => {
                    hud_events.push_view(kind, input_id, arg);
                }
                ui::hud_layer::Click::ModInput { mod_id, input_id } => {
                    intents
                        .0
                        .push(Intent::Game(ui::intent::GameAction::ModInput {
                            mod_id,
                            input_id,
                        }));
                }
            }
        }
        // A view mod reads whether the HUD takes the pointer
        // (`ui_captured_pointer`), so a click on a HUD control does not also
        // reach the world.
        if hud_events.wanted
            && let Some(assets) = ui.assets.as_mut()
        {
            hud_events.captured = ui.over.captures(assets, &ui.vm, window, point);
        }
    }
    let Ui {
        over,
        assets,
        vm,
        stack,
        scale_factor,
        settings_revision,
        ..
    } = &mut *ui;
    if let Some(mut frame) = drawing((assets, vm, stack), (*scale_factor, *settings_revision))
        && let Some(console_layer) = over.console(&mut frame, window)
    {
        layers.push(console_layer);
        layer_roles.push(ui::over_play::LayerRole::Console);
    }
    ui.layers = layers;
    ui.layer_roles = layer_roles;
    // In a window the summary waiting for its OK frees the pointer and
    // holds the player as a screen does, and so does the console.
    open.is_open = ui.stack.is_open() || hold.0 || ui.vm.console.is_some();
    open.live_overlay = ui.stack.live_overlay();
    open.typing = open.live_overlay && ui.stack.typing();
    states.0.retain(|key, _| !key.starts_with("ui_"));
    for screen in ui.stack.screens() {
        states.0.insert(format!("ui_{}", screen.0), true);
    }
    states.0.insert("ui".into(), open.is_open);
}

/// What is drawn over play, with its layouts as read, and what a frame of
/// it is drawn with, when the assets are read.
fn over_parts(ui: &mut Ui) -> Option<(&mut ui::over_play::OverPlay, ui::hud_layer::Frame<'_>)> {
    let Ui {
        over,
        assets,
        vm,
        stack,
        scale_factor,
        settings_revision,
        ..
    } = ui;
    let frame = drawing((assets, vm, stack), (*scale_factor, *settings_revision))?;
    Some((over, frame))
}

/// What a frame drawn over play is drawn with, when the assets are read:
/// the stack's brush, the display's scale factor and how many times the
/// settings changed.
fn drawing<'a>(
    (assets, vm, stack): (&'a mut Option<GuiAssets>, &'a ViewModel, &Stack),
    (scale_factor, settings): (f32, u32),
) -> Option<ui::hud_layer::Frame<'a>> {
    Some(ui::hud_layer::Frame {
        assets: assets.as_mut()?,
        vm,
        brush: stack.brush(),
        scale_factor,
        settings,
    })
}

/// Places the floating target block and the floating words with the
/// frame's camera, and puts them into the frame's layers in place of the
/// ones `step` put there. It runs after the transforms are propagated, after
/// the target's point is projected (`target_view`) and after the floating
/// words are projected (`floaty_view`). When either moved, `draw` runs
/// again after it, so the frame shows both where this frame's camera sees
/// them. The rest of the HUD stays as `step` drew it.
fn float_layers(mut ui: ResMut<Ui>) {
    let ui = &mut *ui;
    let window = ui.floating.window;
    let shown = ui.floating.shown;
    let before = ui.floating.block.take();
    ui.floating.point = None;
    ui.floating.changed = false;
    // The block is placed whenever `step` made the HUD, also while a
    // conversation covers it, so that it holds its place as before.
    if let Some(at) = ui.floating.block_at {
        // Called once a frame, which `hud::FloatHold` counts on.
        let pointer = ui.float_pointer;
        let (block, floating) = over_parts(ui)
            .map(|(over, mut frame)| over.hud.target_overlay(&mut frame, window, pointer))
            .unwrap_or((None, false));
        let hud_idx = ui
            .layer_roles
            .iter()
            .position(|&role| role == ui::over_play::LayerRole::Hud);
        if shown
            && block != before
            && let Some(hud) = hud_idx.and_then(|idx| ui.layers.get_mut(idx))
        {
            let was = before.map_or(0, |block| block.quads.len());
            let quads = block.iter().flat_map(|block| block.quads.iter().cloned());
            hud.quads.splice(at..at + was, quads);
            ui.floating.changed = true;
        }
        if floating {
            ui.floating.point = ui.vm.target.as_ref().and_then(|target| target.point);
        }
        ui.floating.block = block;
    }
    let before = ui.floating.words.take();
    if !shown {
        return;
    }
    let words = over_parts(ui).and_then(|(over, mut frame)| over.floaty(&mut frame, window));
    if words != before {
        let floaty_idx = ui
            .layer_roles
            .iter()
            .position(|&role| role == ui::over_play::LayerRole::Floaty);
        match (floaty_idx, &words) {
            (Some(idx), Some(words)) => ui.layers[idx] = words.clone(),
            (Some(idx), None) => {
                ui.layers.remove(idx);
                ui.layer_roles.remove(idx);
            }
            (None, Some(words)) => {
                let insert_at = ui
                    .layer_roles
                    .iter()
                    .position(|&role| role == ui::over_play::LayerRole::Hud)
                    .map_or(0, |idx| idx + 1)
                    .min(ui.layers.len());
                ui.layers.insert(insert_at, words.clone());
                ui.layer_roles
                    .insert(insert_at, ui::over_play::LayerRole::Floaty);
            }
            (None, None) => {}
        }
        ui.floating.changed = true;
    }
    ui.floating.words = words;
}

/// Whether `float_layers` changed this frame's layers, so that they are
/// drawn again.
fn floated(ui: Res<Ui>) -> bool {
    ui.floating.changed
}

/// KOTOR 2's status summary waiting for its OK (`progress`) takes this
/// frame's keys and click. The pointer over the OK lights it. A click on
/// the OK closes the summary. So do Enter, Escape, and a pad's A, B, X and
/// Y, as KOTOR 2 closes it on its accept, back and the pad's two other face
/// buttons.
fn summary_input(ui: &mut Ui, input: &mut ui::input::UiInput) {
    use ui::input::Key;
    let over =
        ui.summary_ok
            .zip(input.pointer)
            .is_some_and(|([left, top, width, height], [x, y])| {
                (left..left + width).contains(&x) && (top..top + height).contains(&y)
            });
    let pressed = input
        .keys
        .iter()
        .any(|key| matches!(key, Key::Activate | Key::Back | Key::Primary | Key::Second));
    ui.summary_hover = over;
    ui.summary_closed |= pressed || (input.click && over);
    input.keys.clear();
    input.click = false;
}

/// The keys of play that `step` reads: the screens' keys (`in_game`), and
/// the Hide interface key, which hides the HUD or shows it again. Any open
/// screen (the menu that Escape opens, a page, a store) shows the HUD
/// again, so a player who forgets the key gets it back from the menu.
/// `screens` says which screens the keys may open (all of them when it is
/// `None`). It returns whether Escape asked for a menu that `screens` keeps
/// from opening (`MenuKeyPressed`).
pub(crate) fn play_keys(
    ui: &mut Ui,
    input: &mut ui::input::UiInput,
    actions: Option<&crate::pad::Actions>,
    screens: Option<&InGameScreens>,
) -> bool {
    let hide = ui.vm.dialog.is_none()
        && actions.is_some_and(|actions| {
            actions.pressed(crate::settings::Action::HideInterface)
                || ui.hotkeys.iter().any(|name| name == HIDE_INTERFACE)
        });
    let menu_asked = in_game(ui, input, actions, screens);
    ui.hud_hidden ^= hide;
    ui.hud_hidden &= !ui.stack.is_open();
    menu_asked
}

/// The console's name of the Hide interface key (`ui hotkey
/// hide_interface`).
const HIDE_INTERFACE: &str = "hide_interface";

/// The screens' keys in a game: Escape (or gamepad Start) opens the menu
/// at its options; I, J, M, P and K (a pad's Select, the inventory) open
/// their screens, or switch the open tab to theirs, or close theirs, but
/// not during a conversation. The equipment, character and messages pages
/// have keys of their own once the player binds them.
///
/// A screen that `screens` does not allow does not open from its key, and
/// its key does not switch the open tab to it. Its key still closes it when
/// it is open. When the menu is not allowed, Escape with no screen open
/// opens nothing and the function returns true, so that `step` sends
/// `MenuKeyPressed`. That happens during a conversation too.
fn in_game(
    ui: &mut Ui,
    input: &mut ui::input::UiInput,
    actions: Option<&crate::pad::Actions>,
    screens: Option<&InGameScreens>,
) -> bool {
    use crate::settings::Action;
    use ui::input::Key;
    let opens = |screen: InGameScreen| screens.is_none_or(|screens| screens.opens(screen));
    let mut menu_asked = false;
    if !ui.stack.is_open() && input.keys.contains(&Key::Back) {
        input.keys.retain(|key| *key != Key::Back);
        if screens.is_none_or(|screens| screens.menu) {
            ui.stack.open("options_in_game", &ui.vm);
        } else {
            menu_asked = true;
        }
    }
    // A conversation takes the screen, as in KOTOR: no key opens a screen
    // over it, and the map open when one begins closes (its return to the
    // Ebon Hawk). A screen a script opens meanwhile (party selection) stays.
    if ui.vm.dialog.is_some() {
        if ui.stack.top().is_some_and(|top| top.0 == "map") {
            ui.stack.clear();
        }
        return menu_asked;
    }
    let scripted = std::mem::take(&mut ui.hotkeys);
    let Some(actions) = actions else {
        return menu_asked;
    };
    let pressed =
        |action, name: &str| actions.pressed(action) || scripted.iter().any(|s| s == name);
    // A datapad's box up: the journal key opens the inventory's datapads
    // with that one chosen, its words beside the list. That needs both the
    // journal's key and the inventory allowed.
    if pressed(Action::Journal, "journal")
        && opens(InGameScreen::Journal)
        && opens(InGameScreen::Inventory)
        && !ui.stack.is_open()
        && let Some(item) = ui.datapad_up.take()
    {
        ui.stack.open(&format!("inventory:{item}"), &ui.vm);
        ui.datapad_read = Some(item);
        return menu_asked;
    }
    for (action, screen, name) in HOTKEYS {
        if !pressed(action, name) {
            continue;
        }
        // A screen left out neither opens nor takes the tab, but its key
        // still closes it.
        let allowed = opens(screen);
        // The action bar setup and the messages are pages under a tab (the
        // abilities' and the journal's), so their keys turn the menu to
        // them as a tab's key does.
        let tab = ui::screens::tabs::under_tabs;
        match ui.stack.top() {
            None if allowed => {
                ui.stack.open(name, &ui.vm);
            }
            None => {}
            Some(top) if top.0 == name => ui.stack.clear(),
            Some(top) if allowed && tab(top.0) && tab(name) => {
                ui.stack.switch(name, &ui.vm);
            }
            Some(_) => {}
        }
    }
    menu_asked
}

/// The screens a key opens in a game: the key, the screen, and the
/// screen's name.
const HOTKEYS: [(crate::settings::Action, InGameScreen, &str); 9] = {
    use crate::settings::Action;
    [
        (Action::Inventory, InGameScreen::Inventory, "inventory"),
        (Action::Equipment, InGameScreen::Equipment, "equip"),
        (Action::Character, InGameScreen::Character, "character"),
        (Action::Messages, InGameScreen::Messages, "messages"),
        (Action::Journal, InGameScreen::Journal, "journal"),
        (Action::Map, InGameScreen::Map, "map"),
        (Action::Party, InGameScreen::Party, "party"),
        (Action::Abilities, InGameScreen::Abilities, "abilities"),
        (Action::BarSetup, InGameScreen::ActionBar, ActionBar::NAME),
    ]
};

/// The player down closes every screen once (`Stack::fell`), before a
/// script's panel for the fall opens; the whole party down (I30 P13) holds
/// the lost box open on every seat, the host's with Load, until the world
/// is no longer lost.
pub fn fall(
    mut ui: ResMut<Ui>,
    presented: Option<Res<crate::sim_host::PresentedSnapshot>>,
    own: Option<Res<crate::sim_host::OwnSeat>>,
    here: Option<Res<crate::sim_host::WorldHere>>,
) {
    let ui = &mut *ui;
    let (down, lost) = presented
        .zip(own.as_ref())
        .map_or((false, false), |(presented, own)| {
            let snapshot = presented.0.current();
            (dead(snapshot, own.0), snapshot.lost.is_some())
        });
    ui.stack.fell(down || lost);
    // The host is the machine the world runs on, whatever seat its player
    // has: a guest may play the main character (`lost_view_host`).
    ui.vm.lost = lost.then(|| ui::vm::LostView {
        host: lost_view_host(here.as_deref()),
    });
    ui.stack.sync("lost", lost, &ui.vm);
}

/// Whether this machine's lost box offers Load: the world runs here (alone
/// or hosting), not on another player's machine.
pub(crate) fn lost_view_host(here: Option<&crate::sim_host::WorldHere>) -> bool {
    here.is_some()
}

/// `seat`'s body is down or dead (a seat that watches is not).
fn dead(snapshot: &sim::Snapshot, seat: sim::Seat) -> bool {
    snapshot
        .body(seat)
        .and_then(|entity| entity.fighter.as_ref())
        .is_some_and(|fighter| !fighter.alive())
}

/// A quad's corners in the window (its layer's layout placed in `size`,
/// `DrawList::placed`) and its texture coordinates, after its clip and
/// turn; `None` when nothing of it shows.
fn corners(quad: &Quad, layer: &DrawList, size: Vec2) -> Option<[([f32; 2], [f32; 2]); 4]> {
    let [rx, ry, rw, rh] = quad.rect;
    if rw <= 0.0 || rh <= 0.0 {
        return None;
    }
    let [cx, cy, cw, ch] = quad.clip.unwrap_or(quad.rect);
    let (left, top) = (rx.max(cx), ry.max(cy));
    let (right, bottom) = ((rx + rw).min(cx + cw), (ry + rh).min(cy + ch));
    if right <= left || bottom <= top {
        return None;
    }
    let (scale, [ox, oy]) = layer.placed((size.x, size.y));
    // A wide quad's sides are the window's (`DrawList::wide`).
    let wide = layer.wide.contains(&quad.texture);
    let place = |x: f32, y: f32| {
        let across = if wide {
            (x - rx) / rw * size.x
        } else {
            ox + x * scale
        };
        [-size.x / 2.0 + across, size.y / 2.0 - (oy + y * scale)]
    };
    let centre = [rx + rw / 2.0, ry + rh / 2.0];
    let at = |x: f32, y: f32| {
        let (u, v) = texel(quad, (x - rx) / rw, (y - ry) / rh);
        let [x, y] = turn([x, y], centre, quad.spin);
        (place(x, y), [u, v])
    };
    Some([
        at(left, top),
        at(right, top),
        at(right, bottom),
        at(left, bottom),
    ])
}

/// A texture with its mipmaps (each half the last, averaged), so a screen
/// drawn smaller than its layout reads them (`ui.wesl`). The levels larger
/// than the GPU takes are left out, as the scene's textures are reduced
/// (`scene::fit_to_gpu`).
fn upload(assets: &GuiAssets, id: TextureId, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    let pixels = assets.pixels(id)?;
    let mut mips = if assets.drawn_at_own_size(id) {
        vec![pixels.rgba.clone()]
    } else {
        mipmaps(pixels.width, pixels.height, &pixels.rgba)
    };
    let (mut width, mut height) = (pixels.width.max(1), pixels.height.max(1));
    let side = crate::scene::texture_side();
    if width.max(height) > side {
        let mut level = 0;
        while (width.max(height) >> level) > side && level + 1 < mips.len() {
            level += 1;
        }
        mips.drain(..level);
        let (from_width, from_height) = (width, height);
        (width, height) = ((width >> level).max(1), (height >> level).max(1));
        warn!(
            "a screen's texture ({from_width}x{from_height}) is larger than this GPU takes \
             ({side} texels a side); it is drawn at {width}x{height}"
        );
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = mips.len() as u32;
    image.data = Some(match mips.len() {
        1 => mips.remove(0),
        _ => mips.concat(),
    });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        ..ImageSamplerDescriptor::linear()
    });
    Some(images.add(image))
}

/// `rgba` (`width` × `height`) and each level below it down to one texel
/// across, each texel the average of the two by two above it.
fn mipmaps(width: u32, height: u32, rgba: &[u8]) -> Vec<Vec<u8>> {
    let mut levels = vec![rgba.to_vec()];
    let (mut w, mut h) = (width.max(1) as usize, height.max(1) as usize);
    while w > 1 || h > 1 {
        let above = levels.last().expect("the first level");
        levels.push(asset_odyssey::texture::halved(above, w, h));
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    levels
}

/// Advances a pending main-menu campaign switch once the target 3D scene is
/// ready, requesting a GPU snapshot of `screens` on this frame so the next
/// frame can swap cleanly and run the transition wipe.
fn sync_switch(
    mut switch: ResMut<CampaignSwitch>,
    mut ui: ResMut<Ui>,
    mut drawn: ResMut<Drawn>,
    scenes: Res<crate::gui_scene::GuiScenes>,
    mut composites: Query<&mut UiComposite, With<UiCamera>>,
) {
    if let Some(target) = switch.waiting {
        if drawn.camera.is_none() {
            switch.waiting = None;
            crate::screens::set_campaign(&mut ui, target);
        } else if scenes.main_menu_ready(target) {
            switch.waiting = None;
            switch.captured = Some(target);
            drawn.fresh = REDRAWN;
        }
    }
    let Some(camera) = drawn.camera else {
        return;
    };
    let Ok(mut composite) = composites.get_mut(camera) else {
        return;
    };
    composite.capture = switch.captured.is_some();
    if let Some(active) = &switch.active {
        composite.progress = (active.elapsed / active.duration).clamp(0.0, 1.0);
        composite.direction = active.direction;
        composite.tint = active.tint;
    } else {
        composite.progress = -1.0;
    }
}

/// Rebuilds built-in combat mode input bindings when the UI campaign changes.
/// K1 screens then omit TSL-only default bindings such as weapon swap.
fn sync_campaign_mod_inputs(
    ui: Res<Ui>,
    mut mod_inputs: Option<ResMut<crate::settings::ActiveModInputs>>,
    mut last_campaign: Local<Option<vfs::Game>>,
) {
    if ui.combat_modes.is_empty() {
        return;
    }
    let Some(campaign) = ui.vm.session.campaign else {
        return;
    };
    if *last_campaign == Some(campaign) {
        return;
    }
    *last_campaign = Some(campaign);
    if let Some(mod_inputs) = mod_inputs.as_mut() {
        mod_inputs
            .0
            .merge_combat_modes(&ui.combat_modes, campaign == vfs::Game::Kotor2);
    }
}

/// The screens' camera draws their image only while it changes (`fresh`)
/// or shows a 3D view; the rest of the time the image keeps what it shows,
/// and the frame pays for no camera to draw it again. It also draws while a
/// pipeline warm-up is under way, which compiles its pipelines through it.
fn rest_screens(
    mut drawn: ResMut<Drawn>,
    mut cameras: Query<&mut Camera, (With<ScreensCamera>, Without<UiCamera>)>,
    warmup: Option<Res<crate::pipelines::WarmingUp>>,
) {
    let draws = drawn.fresh > 0 || drawn.live || warmup.is_some();
    drawn.fresh = drawn.fresh.saturating_sub(1);
    let Some((screens, ..)) = drawn.screens else {
        return;
    };
    if let Ok(mut camera) = cameras.get_mut(screens)
        && camera.is_active != draws
    {
        camera.is_active = draws;
    }
}

/// The share of the time the world behind a docked menu may take while it
/// rests, and the shortest time between two of its redraws, in seconds.
const WORLD_SHARE: f32 = 0.1;
const WORLD_REFRESH: f32 = 0.25;
/// How many frames the world is drawn for after a setting or the window
/// changes while it rests, or once it starts to rest when it was not drawn
/// the frame before. A game played alone holds the world under a menu
/// (`sim_host::menu_holds_world`), and in a game others can join a world
/// seen while the main character waits in a menu changes little. The
/// frames drawn before therefore stay the temporal anti-aliasing's
/// history, and it keeps them.
const WORLD_FRAMES: u8 = 3;
/// The longest time between two redraws while a change waits for its
/// shaders to build (`graphics_guard::Measuring::settling`), in seconds.
const SETTLE_REFRESH: f32 = 0.5;
const COSTS_KEPT: usize = 5;
/// A live world starts to rest once its frames take more than
/// `REST_ABOVE` seconds. A resting world goes live again once its frames
/// take less than `LIVE_BELOW`. The gap between the two keeps a world near
/// the line from going back and forth.
const REST_ABOVE: f32 = 0.040;
const LIVE_BELOW: f32 = 0.030;
/// The frames judged are the last `LIVE_FRAMES` that drew the world, or
/// fewer that last `LIVE_TIME` seconds in all, but never fewer than
/// `LEAST_LIVE_FRAMES`. Their middle time is judged, so that a few frames
/// that build shaders do not make the world rest.
const LIVE_FRAMES: usize = 15;
const LIVE_TIME: f32 = 0.5;
const LEAST_LIVE_FRAMES: usize = 5;
/// How many costs measured while the world rests, since it started to
/// rest or since the last change, are enough to judge it by.
const FRESH_COSTS: usize = 3;

/// The world behind a docked menu: whether it is live, and between the
/// times it is drawn while it rests.
#[derive(Default)]
struct WorldRest {
    /// A frame that draws the world takes too long for it to be live, so
    /// it rests.
    slow: bool,
    /// The times of the last frames that each followed a frame that drew
    /// the world, in seconds. They are kept in play, while the world is
    /// live, and while the graphics guard times a resting world.
    times: Vec<f32>,
    /// The settings and the window with which the world was last timed too
    /// slow to be live. The costs measured at rest do not make it live
    /// again with the same ones.
    slow_at: Option<Stamp>,
    /// The world rested in the last frame, so a still of it is kept.
    resting: bool,
    /// The seconds since the world was last drawn.
    since: f32,
    /// The frames in a row that will draw the world, after a change or a
    /// redraw at rest.
    frames_to_draw: u8,
    /// The last frame drew the world, so this frame's time is the world's.
    drew_last: bool,
    /// The times of the frames since the last redraw began, in seconds.
    cycle: Vec<f32>,
    /// How many of the frames in `cycle` drew the world.
    cycle_drawn: usize,
    /// The seconds a frame that draws the world costs over one that does
    /// not, as measured in the last `COSTS_KEPT` redraws. Their middle is
    /// the cost, so that one hitch does not stretch the time between
    /// redraws.
    costs: Vec<f32>,
    /// How many costs were measured since the world started to rest or
    /// since the last change.
    fresh: usize,
    /// The middle time of a frame of the menu alone, in seconds.
    menu: f32,
    /// The settings and the window of the last frame. A change to either
    /// draws the world again.
    stamp: Stamp,
    /// A menu was open in the last frame, over the world or docked beside
    /// it. The frame a menu opens during play is captured for a save's
    /// screenshot (`save_shot`).
    menu_last: bool,
}

/// The settings' revision and the window's size in one frame.
#[derive(Clone, Copy, Default, PartialEq)]
struct Stamp {
    revision: u32,
    window: (f32, f32),
}

/// What changed since the last frame (`WorldRest::note_frame`).
struct Changed {
    settings: bool,
    window: bool,
}

impl WorldRest {
    /// One frame of a docked world the guard does not keep live
    /// (`rest_scene`): whether the world is drawn, whether the frame is
    /// kept as the still, and whether the still is shown. `moving` says the
    /// menu moves, `pressed` that a key or button is down, then whether
    /// the world is timed or its shaders settle, and whether the settings
    /// or the window changed this frame. A frame drawn after the window
    /// changed is always kept, so a still of the window's size exists before
    /// a press stops the drawing.
    fn rest_frame(
        &mut self,
        dt: f32,
        moving: bool,
        pressed: bool,
        (timing, settling): (bool, bool),
        (revised, resized): (bool, bool),
    ) -> (bool, bool, bool) {
        self.since += dt;
        if self.resting {
            self.cycle.push(dt);
            if self.drew_last {
                self.cycle_drawn += 1;
            }
        }
        let unkept = !self.resting || resized;
        let interval = if settling {
            self.interval().min(SETTLE_REFRESH)
        } else {
            self.interval()
        };
        if unkept || revised {
            self.frames_to_draw = if self.drew_last && !revised && !resized {
                1
            } else {
                WORLD_FRAMES
            };
        } else if self.frames_to_draw == 0 && !moving && (timing || self.since >= interval) {
            self.frames_to_draw = 1;
        }
        let drawn = self.frames_to_draw > 0 && (unkept || !pressed && !moving);
        if drawn {
            if !self.drew_last {
                self.close_cycle();
            }
            self.frames_to_draw -= 1;
            self.since = 0.0;
        }
        self.resting = true;
        self.drew_last = drawn;
        (
            drawn,
            drawn && (self.frames_to_draw == 0 || moving || unkept),
            !drawn,
        )
    }

    /// Notes a frame that took `dt` seconds, and returns what changed
    /// since the last one. A frame is timed when the frame before it drew
    /// the world. It is not timed when the world rests beside the menu and
    /// the graphics guard does not time it. The frames timed are forgotten
    /// while a change waits for its shaders.
    fn note_frame(
        &mut self,
        dt: f32,
        stamp: Stamp,
        docked: bool,
        measuring: &crate::graphics_guard::Measuring,
    ) -> Changed {
        let changed = Changed {
            settings: self.stamp.revision != stamp.revision,
            window: self.stamp.window != stamp.window,
        };
        if changed.settings || changed.window {
            self.stamp = stamp;
            self.times.clear();
            self.fresh = 0;
        }
        if measuring.settling || docked && self.slow && !measuring.timing {
            self.times.clear();
        } else if self.drew_last {
            if self.times.len() >= LIVE_FRAMES {
                self.times.remove(0);
            }
            self.times.push(dt);
        }
        changed
    }

    /// Whether the world is live, after the frames timed and the costs
    /// measured so far.
    fn judge(&mut self) -> bool {
        let timed = self.times.len() >= LEAST_LIVE_FRAMES
            && (self.times.len() >= LIVE_FRAMES || self.times.iter().sum::<f32>() >= LIVE_TIME);
        let frame = timed.then(|| crate::graphics_guard::median(&self.times));
        let now = Some(self.stamp);
        if !self.slow {
            if frame.is_some_and(|frame| frame > REST_ABOVE) {
                self.slow = true;
                self.slow_at = now;
                self.fresh = 0;
                self.times.clear();
            }
        } else if frame.is_some_and(|frame| frame < LIVE_BELOW)
            || self.slow_at != now && self.estimate().is_some_and(|frame| frame < LIVE_BELOW)
        {
            self.slow = false;
            self.times.clear();
        } else if frame.is_some() {
            self.slow_at = now;
        }
        !self.slow
    }

    /// The seconds a frame that draws the world takes, as the menu alone
    /// and the costs measured since the world started to rest or since the
    /// last change, once there are `FRESH_COSTS` of them.
    fn estimate(&self) -> Option<f32> {
        let fresh = self.costs.len().checked_sub(FRESH_COSTS)?;
        (self.fresh >= FRESH_COSTS)
            .then(|| self.menu + crate::graphics_guard::median(&self.costs[fresh..]))
    }

    /// Forgets the still and the redraws of a resting world.
    fn stop_resting(&mut self) {
        self.resting = false;
        self.since = 0.0;
        self.frames_to_draw = 0;
        self.cycle.clear();
        self.cycle_drawn = 0;
    }

    /// Measures `cost` from the frames since the last redraw began, as the
    /// time they took over as many frames of the menu alone. The menu
    /// alone is their middle time. The cost is measured over all of them,
    /// because a frame that the GPU draws late holds back a later frame
    /// rather than its own.
    fn close_cycle(&mut self) {
        let cycle = std::mem::take(&mut self.cycle);
        let drawn = std::mem::take(&mut self.cycle_drawn);
        if drawn == 0 || drawn * 2 > cycle.len() {
            return;
        }
        let menu = crate::graphics_guard::median(&cycle);
        let extra = (cycle.iter().sum::<f32>() - menu * cycle.len() as f32).max(0.0);
        if self.costs.len() >= COSTS_KEPT {
            self.costs.remove(0);
        }
        self.costs.push(extra / drawn as f32);
        self.menu = menu;
        self.fresh += 1;
    }

    /// The seconds between two redraws at rest: as long as keeps the world
    /// to `WORLD_SHARE` of the time, and no shorter than `WORLD_REFRESH`.
    fn interval(&self) -> f32 {
        (crate::graphics_guard::median(&self.costs) / WORLD_SHARE).max(WORLD_REFRESH)
    }
}

/// The 3D world's scene camera rests while an opaque full-screen menu covers
/// the entire viewport (and pipeline warm-up is not running). Beside a menu
/// docked to the window's edge, the world shows. The menu and the world
/// share each frame, so a frame that draws the world takes the world's
/// time.
///
/// The world beside a docked menu is live while the machine keeps up: it
/// is drawn on every frame, as in play, with nothing skipped. It rests only
/// when drawing it on every frame would make the menu sluggish. It starts
/// to rest when the middle time of its last frames is over 40 ms, and goes
/// live again when it is under 30 ms (`WorldRest::judge`). The frames
/// judged are the last 15 that drew the world, or as many as last 0.5
/// seconds, and at least 5. The frames of play before the menu opened count
/// too. After a setting or the window changes, only the frames drawn with
/// the change count, and none while the change waits for its shaders. When
/// the world starts to rest, the last live frame is kept as its still.
///
/// While it rests, the window shows the last frame it drew as a still
/// between the times it is drawn (`UiComposite::show_still`).
///
/// - It is drawn one frame at a time, as rarely as keeps its frames to 10%
///   of the time and no more often than 4 times a second. With a world
///   frame of 50 ms, it is drawn every 0.5 seconds; with one of 150 ms,
///   every 1.5 seconds. The menu draws at the display's rate in between.
///   Each of these frames measures what the world costs, and once 3 of
///   them say a frame with the world takes less than 30 ms, the world goes
///   live again. The costs do not make it live again with the settings
///   and the window with which its frames were last timed too slow.
/// - After a setting or the window changes, the world is drawn for 3
///   frames in a row, for the temporal anti-aliasing's history. Then the
///   graphics guard waits 1 second for the change's shaders, during which
///   the world is drawn at least twice a second, and times the world for
///   at most 0.75 seconds (`graphics_guard`). Those frames are judged too,
///   so a change that makes the world fast makes it live again. The menu
///   runs at the world's frame rate during those 3 frames and that timing,
///   and at the display's rate otherwise.
/// - A frame in which the player pressed a key, a button or the mouse
///   never draws the world, unless no still is kept yet, so the menu shows
///   what the press did one frame after it however slowly the world draws.
///   Nor does a frame in which the player holds the mouse's button down,
///   so a slider dragged across several values does not draw the world for
///   each of them. The world is drawn once the button is let go.
/// - While the datapad moves in or out (`ui::motion`), the world is drawn
///   once if no still is kept yet, before the page over it fades, and kept
///   as a still for the rest of the move. The frames left after a change
///   are drawn once the move ends.
///
/// While the camera moves back to the middle as the datapad leaves for
/// play, the world is drawn each frame.
#[allow(clippy::too_many_arguments)]
fn rest_scene(
    ui: Res<Ui>,
    time: Res<Time<Real>>,
    scene_hold: Option<Res<crate::lifecycle_view::SceneHold>>,
    world: Option<Res<crate::sim_host::WorldHere>>,
    mut taking: Option<ResMut<crate::save_shot::Taking>>,
    mut shot: Option<ResMut<crate::save_shot::SaveShot>>,
    windows: Query<(), With<bevy::window::PrimaryWindow>>,
    mut temporal_cut: Option<ResMut<crate::temporal::TemporalCut>>,
    mut cameras: Query<
        &mut Camera,
        (
            crate::lifecycle_view::SceneCamera,
            Without<crate::pipelines::MenuPrewarmCamera>,
        ),
    >,
    mut composites: Query<&mut crate::ui_composite::UiComposite>,
    measuring: Option<Res<crate::graphics_guard::Measuring>>,
    mut rest: Local<WorldRest>,
) {
    // The frame a menu opens during play, over the world or docked beside
    // it, is captured for a save's screenshot, and so is the frame after a
    // quick save's key (`save_shot`). The world is drawn under the menu for
    // that frame. A popup over play, such as a container's, takes none.
    let menu = ui.stack.covers_world() || ui.stack.docked_width(ui.floating.window).is_some();
    let opened = menu && !rest.menu_last && world.is_some();
    rest.menu_last = menu;
    let fresh = shot
        .as_deref_mut()
        .is_some_and(crate::save_shot::SaveShot::take_fresh);
    // A run with no window, such as a headless one, takes no screenshot,
    // and its frames keep their interface.
    let shooting = (opened || fresh) && taking.is_some() && !windows.is_empty();
    if let Some(taking) = taking.as_deref_mut()
        && taking.0 != shooting
    {
        taking.0 = shooting;
    }
    let held = scene_hold.is_some_and(|hold| hold.0);
    let motion = ui.stack.motion();
    let docked = !held
        && ui.stack.docked_width(ui.floating.window).is_some()
        && !motion.is_some_and(|motion| motion.live());
    let dt = time.delta_secs();
    let measuring = measuring
        .as_deref()
        .cloned()
        .unwrap_or(crate::graphics_guard::Measuring {
            timing: false,
            settling: false,
        });
    let (timing, settling) = (measuring.timing, measuring.settling);
    let stamp = Stamp {
        revision: ui.settings_revision,
        window: ui.floating.window,
    };
    let Changed {
        settings: revised,
        window: resized,
    } = rest.note_frame(dt, stamp, docked, &measuring);
    let (active, keep, still) = if !docked {
        rest.stop_resting();
        // The frame captured for a save's screenshot draws the world under
        // the menu that opened over it.
        let active = !(ui.stack.covers_world() && !held) || shooting;
        rest.drew_last = active;
        (active, false, false)
    } else if shooting || rest.judge() {
        rest.stop_resting();
        rest.drew_last = true;
        (true, false, false)
    } else {
        rest.rest_frame(
            dt,
            motion.is_some(),
            ui.pressed,
            (timing, settling),
            (revised, resized),
        )
    };
    for mut camera in &mut cameras {
        if camera.is_active != active {
            if active
                && !docked
                && motion.is_none()
                && let Some(cut) = temporal_cut.as_deref_mut()
            {
                cut.0 = true;
            }
            camera.is_active = active;
        }
    }
    for mut composite in &mut composites {
        if composite.keep_world != keep
            || composite.show_still != still
            || composite.docked != docked
        {
            composite.keep_world = keep;
            composite.show_still = still;
            composite.docked = docked;
        }
    }
}

/// The datapad's body is made ahead on another thread when a page that a
/// screen drawn in the datapad opens from opens during play, on a window
/// the datapad docks in. It is let go once neither that page nor a screen
/// drawn in the datapad is open (`ui::components::datapad`).
fn datapad_art(mut ui: ResMut<Ui>, mut open: Local<bool>) {
    let open_any = |names: &[&str]| names.iter().any(|name| ui.stack.has(name));
    let in_game = open_any(&ui::screens::DATAPAD_FROM);
    let now = in_game || open_any(&ui::screens::IN_DATAPAD);
    if now == *open {
        return;
    }
    *open = now;
    let high = (ui.floating.window.1 * ui.scale_factor).round() as u32;
    let docks = ui::screens::graphics::docks(ui.floating.window, &ui.vm);
    let Some(assets) = ui.assets.as_mut() else {
        return;
    };
    if now {
        if in_game && docks {
            assets.prepare_datapad(high);
        }
    } else {
        assets.release_datapad();
    }
}

/// The size of the window the screens were last laid out in, or of the
/// frame a run with no window draws.
pub(crate) fn frame_size(ui: &Ui) -> (f32, f32) {
    ui.floating.window
}

/// Whether a menu is docked to the window's edge with the world drawn
/// beside it (`rest_scene`).
pub(crate) fn world_docked(ui: &Ui) -> bool {
    ui.stack.docked_width(ui.floating.window).is_some()
}

/// A scene camera whose view `shift_scene` moved aside.
#[derive(Component)]
struct Shifted;

/// How high over the main character's soles the point that `shift_scene`
/// centres stands, in metres: about the middle of the body.
const SHIFT_AIM_UP: f32 = 1.0;

/// The scene camera's view moved sideways while a menu is docked to the
/// window's left edge, so that the main character stands in the middle of
/// the part of the window left open. Where the character stands on the
/// screen comes from the camera's own projection, without the shift, so it
/// holds for any camera: one that keeps the character off centre, over a
/// shoulder or trailing behind, as well as one that centres it. With no
/// character followed, the view moves by half the menu's width. The camera
/// keeps its place and its field of view. It draws the window's part of a
/// wider view. A camera whose view another system sets is left alone. As
/// the datapad leaves for play, the view moves back to the middle by the
/// share its motion gives (`ui::motion::Motion::beside`).
#[allow(clippy::type_complexity)]
fn shift_scene(
    mut commands: Commands,
    ui: Res<Ui>,
    shot: Option<Res<crate::play_view::ShotTaken>>,
    taking: Option<Res<crate::save_shot::Taking>>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut temporal_cut: Option<ResMut<crate::temporal::TemporalCut>>,
    mut cameras: Query<
        (
            Entity,
            &mut Camera,
            &GlobalTransform,
            &Projection,
            Has<Shifted>,
        ),
        crate::lifecycle_view::SceneCamera,
    >,
) {
    let window = ui.floating.window;
    // On a frame captured for a save screenshot (`save_shot::Taking`), the UI
    // is hidden (`bare_shot`); keep the scene camera unshifted so the shot is
    // framed normally rather than offset for the hidden docked panel.
    let docked = if taking.is_some_and(|taking| taking.0) {
        None
    } else {
        ui.stack.docked_width(window).filter(|width| *width > 0.0)
    };
    let beside = ui.stack.motion().map_or(1.0, |motion| motion.beside);
    let aim = shot
        .as_ref()
        .filter(|shot| shot.shot.is_some())
        .map(|shot| {
            crate::scene::to_bevy_world(shot.soles + Vec3::Z * SHIFT_AIM_UP, origin.as_deref())
        });
    for (entity, mut camera, placed, projection, shifted) in &mut cameras {
        if camera.sub_camera_view.is_some() && !shifted {
            continue;
        }
        let wanted = docked.map(|docked| {
            // Where the character stands, in window pixels right of the
            // middle, as the camera draws it without the shift.
            let off = aim
                .and_then(|aim| across(placed, projection, aim, window))
                .unwrap_or(0.0);
            let shift = (docked / 2.0 - off) * beside;
            let scale = 1000.0 / window.1.max(1.0);
            let size = UVec2::new(
                (window.0 * scale).round() as u32,
                (window.1 * scale).round() as u32,
            );
            let extra = (shift.abs() * scale).round() as u32;
            SubCameraView {
                full_size: UVec2::new(size.x + 2 * extra, size.y),
                offset: Vec2::new(extra as f32 - (shift * scale).round(), 0.0),
                size,
            }
        });
        if camera.sub_camera_view == wanted {
            continue;
        }
        if wanted.is_some() != shifted {
            // A view already moved back to the middle, as the datapad leaves
            // for play, shows the same once it is no longer moved.
            let same = wanted.is_none()
                && (camera.sub_camera_view).is_some_and(|view| view.full_size == view.size);
            if !same && let Some(cut) = temporal_cut.as_deref_mut() {
                cut.0 = true;
            }
            if wanted.is_some() {
                commands.entity(entity).insert(Shifted);
            } else {
                commands.entity(entity).remove::<Shifted>();
            }
        }
        camera.sub_camera_view = wanted;
    }
}

/// How far right of the window's middle a camera placed at `placed` with
/// a perspective `projection` draws the point `at`, in pixels of a window
/// `window` large. None for a point behind the camera's near plane, outside
/// its view, or for another lens.
fn across(
    placed: &GlobalTransform,
    projection: &Projection,
    at: Vec3,
    window: (f32, f32),
) -> Option<f32> {
    let Projection::Perspective(perspective) = projection else {
        return None;
    };
    let seen = placed.affine().inverse().transform_point3(at);
    if seen.z > -perspective.near {
        return None;
    }
    let aspect = window.0 / window.1.max(1.0);
    let ndc = seen.x / -seen.z / ((perspective.fov / 2.0).tan() * aspect);
    (ndc.abs() <= 1.0).then_some(ndc * window.0 / 2.0)
}

/// Whether a window `pixels` large is minimized. A minimized window is 0 by
/// 0 pixels on Windows.
pub(crate) fn minimized(pixels: UVec2) -> bool {
    pixels.cmpeq(UVec2::ZERO).any()
}

/// The size the screens' image is made again at, for a window `pixels`
/// large and an image `image` large, or none when the image is kept. A
/// minimized window keeps the image it had. An image 0 pixels wide cannot
/// be made, and the screens' projection would divide by 0. The image is not
/// made again on every frame while the window stays minimized either.
pub(crate) fn screens_image(image: UVec2, pixels: UVec2) -> Option<UVec2> {
    (!minimized(pixels) && image != pixels).then_some(pixels)
}

#[allow(clippy::too_many_arguments)]
fn draw(
    mut commands: Commands,
    ui: Res<Ui>,
    mut drawn: ResMut<Drawn>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<UiMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut scenes: ResMut<crate::gui_scene::GuiScenes>,
    scene: Query<Option<&RenderTarget>, (With<Camera>, Without<OverlayCamera>)>,
    own: Query<&Camera, With<UiCamera>>,
    mut projections: Query<&mut Projection, With<ScreensCamera>>,
    mut visibility: Query<&mut Visibility>,
    mut facts: ResMut<console::DumpFacts>,
) {
    let drawn = &mut *drawn;
    if facts.wanted() {
        facts.0.insert(
            "ui_drawn".into(),
            serde_json::json!({
                "camera": drawn.camera.is_some(),
                "size": [drawn.size.x, drawn.size.y],
                "runs": drawn.runs.len(),
                "images": drawn.images.len(),
            }),
        );
    }
    if drawn.camera.is_none() {
        let Some(target) = scene.iter().next() else {
            return;
        };
        let mut target_image = Image::new_target_texture(1, 1, TextureFormat::Rgba8Unorm, None);
        target_image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let image = images.add(target_image);
        let mut prev_image = Image::new_target_texture(1, 1, TextureFormat::Rgba8Unorm, None);
        prev_image.texture_descriptor.usage |= TextureUsages::COPY_DST;
        let previous = images.add(prev_image);
        let screens = commands
            .spawn((
                Camera3d::default(),
                Camera {
                    order: 12,
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    ..default()
                },
                RenderTarget::Image(image.clone().into()),
                Msaa::Off,
                Projection::Orthographic(OrthographicProjection::default_3d()),
                Tonemapping::None,
                DebandDither::Disabled,
                Transform::from_xyz(0.0, 0.0, 100.0),
                RenderLayers::layer(LAYER),
                OverlayCamera,
                ScreensCamera,
            ))
            .id();
        // It draws the HUD too, under the screens (`hud`): the HUD's view,
        // its layers given it while there is one.
        let mut camera = commands.spawn((
            crate::reshade::overlay_camera(),
            crate::scene::over_world(13),
            crate::hud::overlay_view(),
            crate::scene::encoded_view(),
            RenderLayers::none(),
            OverlayCamera,
            UiCamera,
            UiComposite::new(image.clone(), previous.clone()),
        ));
        if let Some(target) = target {
            camera.insert(target.clone());
        }
        drawn.camera = Some(camera.id());
        drawn.screens = Some((screens, image, previous));
        drawn.fresh = REDRAWN;
        return;
    }
    let Some((size, pixels)) = own.iter().next().and_then(|camera| {
        Some((
            camera.logical_viewport_size()?,
            camera.physical_viewport_size()?,
        ))
    }) else {
        return;
    };
    // The screens' image the window's pixels, laid out in its points.
    if let Some((screens, image, previous)) = &drawn.screens {
        // `get_mut` marks an image changed, and a changed image is sent to
        // the GPU again, so it is taken only when its size is wrong.
        if let Some(pixels) = images
            .get(image)
            .and_then(|image| screens_image(image.size(), pixels))
            && let Some(mut image) = images.get_mut(image)
        {
            image.resize(Extent3d {
                width: pixels.x,
                height: pixels.y,
                depth_or_array_layers: 1,
            });
            drawn.fresh = REDRAWN;
        }
        if let Some(pixels) = images
            .get(previous)
            .and_then(|prev| screens_image(prev.size(), pixels))
            && let Some(mut prev) = images.get_mut(previous)
        {
            prev.resize(Extent3d {
                width: pixels.x,
                height: pixels.y,
                depth_or_array_layers: 1,
            });
        }
        if !minimized(pixels)
            && let Ok(mut projection) = projections.get_mut(*screens)
            && let Projection::Orthographic(ortho) = &mut *projection
            && !matches!(ortho.scaling_mode,
                ScalingMode::Fixed { width, height } if (width, height) == (size.x, size.y))
        {
            ortho.scaling_mode = ScalingMode::Fixed {
                width: size.x,
                height: size.y,
            };
        }
    }
    // The textures the assets let go, let go here too.
    if let Some(assets) = &ui.assets
        && drawn.forget_released(assets)
    {
        drawn.fresh = REDRAWN;
    }
    // A minimized window keeps the screens' meshes made for the last size
    // it had, rather than laying them out 0 points wide.
    if !minimized(pixels) && drawn.remake(&ui.layers, size) {
        drawn.fresh = REDRAWN;
        if let Some(assets) = &ui.assets {
            drawn.paint_runs(
                &mut commands,
                &ui.layers,
                (size, assets),
                (&mut *meshes, &mut *materials, &mut *images),
                Some(&mut *scenes),
                &mut visibility,
                LAYER,
            );
        }
    }
    drawn.show_views(&mut materials, &scenes);
}

/// Where a run of quads is drawn (`gui_scene::Place`): the box around its
/// corners, rounded to logical pixels.
fn place_of(positions: &[[f32; 3]]) -> crate::gui_scene::Place {
    let (mut low, mut high) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for &[x, y, _] in positions {
        low = low.min(Vec2::new(x, y));
        high = high.max(Vec2::new(x, y));
    }
    let size = high - low;
    [low.x, low.y, size.x, size.y].map(|at| at.round() as i32)
}

impl Drawn {
    /// Each 3D view's material samples the image its control shows this
    /// frame (`GuiScenes::shown`): the view's own, or while the view
    /// waits for its first whole picture, the picture shown in its place
    /// before it. `get_mut` marks a material changed, so a material is
    /// taken only when its image changes.
    fn show_views(&self, materials: &mut Assets<UiMaterial>, scenes: &crate::gui_scene::GuiScenes) {
        let views = (self.materials.iter()).filter(|(key, _)| key.0.0 >= TextureId::SCENES);
        for (key, material) in views {
            let Some(image) = scenes.shown(key.0) else {
                continue;
            };
            if (materials.get(material)).is_some_and(|shown| shown.texture.as_ref() != Some(&image))
                && let Some(mut shown) = materials.get_mut(material)
            {
                shown.texture = Some(image);
            }
        }
    }

    /// Every image and material forgotten, and the meshes made again: the
    /// assets they were made from were replaced by others. The new assets
    /// number their textures from the start again, so each run is given its
    /// material again even where the texture's number is the same.
    pub(crate) fn forget_all(&mut self) {
        self.images.clear();
        self.materials.clear();
        self.layers.clear();
        for run in &mut self.runs {
            run.key = None;
        }
    }

    /// The images and materials of the textures `assets` let go, let go
    /// here too. Whether any were.
    pub(crate) fn forget_released(&mut self, assets: &GuiAssets) -> bool {
        if assets.released() == self.released {
            return false;
        }
        self.released = assets.released();
        let kept = |id: &TextureId| {
            *id == TextureId::WHITE
                || assets.scene_of(*id).is_some()
                || assets.pixels(*id).is_some()
        };
        self.images.retain(|id, _| kept(id));
        self.materials.retain(|(id, ..), _| kept(id));
        true
    }

    /// Whether `layers` in a window of `size` are not what the meshes were
    /// made from. They are taken as what the meshes are made from next.
    pub(crate) fn remake<L: std::borrow::Borrow<DrawList>>(
        &mut self,
        layers: &[L],
        size: Vec2,
    ) -> bool {
        let same = self.layers.len() == layers.len()
            && self.layers.iter().zip(layers).all(|(a, b)| a == b.borrow());
        if same && self.size == size {
            return false;
        }
        self.layers = layers.iter().map(|layer| layer.borrow().clone()).collect();
        self.size = size;
        true
    }

    /// `layers`, laid out in a window of `size` logical pixels, as runs of
    /// quads on the render layer `layer`. Their meshes, materials and
    /// textures are made as they are first needed, and those of the frame
    /// before are kept when unchanged. Without `scenes`, a 3D view is
    /// drawn as nothing.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn paint_runs<L: std::borrow::Borrow<DrawList>>(
        &mut self,
        commands: &mut Commands,
        layers: &[L],
        (size, assets): (Vec2, &GuiAssets),
        (meshes, materials, images): (
            &mut Assets<Mesh>,
            &mut Assets<UiMaterial>,
            &mut Assets<Image>,
        ),
        mut scenes: Option<&mut crate::gui_scene::GuiScenes>,
        visibility: &mut Query<&mut Visibility>,
        layer: usize,
    ) {
        let drawn = self;
        let mut runs: Vec<Run> = Vec::new();
        for placed in layers.iter().map(std::borrow::Borrow::borrow) {
            for quad in &placed.quads {
                if scenes.is_none() && assets.scene_of(quad.texture).is_some() {
                    continue;
                }
                let Some(corners) = corners(quad, placed, size) else {
                    continue;
                };
                let key = (quad.texture, quad.additive, quad.grey);
                if runs.last().is_none_or(|run| run.key != key) {
                    runs.push(Run {
                        key,
                        positions: Vec::new(),
                        uvs: Vec::new(),
                        colors: Vec::new(),
                    });
                }
                let z = runs.len() as f32 * 0.01;
                let color = quad.color;
                let run = runs.last_mut().expect("pushed above");
                for (position, uv) in corners {
                    run.positions.push([position[0], position[1], z]);
                    run.uvs.push(uv);
                    run.colors.push(color);
                }
            }
        }
        let count = runs.len();
        drawn.live = runs.iter().any(|run| assets.scene_of(run.key.0).is_some());
        // Where each 3D view is laid out: a new view shows the picture
        // shown there before it until its own is whole (`GuiScenes::place`).
        if let Some(scenes) = scenes.as_deref_mut() {
            for run in runs
                .iter()
                .filter(|run| assets.scene_of(run.key.0).is_some())
            {
                scenes.place(run.key.0, place_of(&run.positions), images);
            }
        }
        for (at, run) in runs.into_iter().enumerate() {
            let Run {
                key,
                positions,
                uvs,
                colors,
            } = run;
            let geometry = (positions, uvs, colors);
            let material = if let Some(material) = drawn.materials.get(&key) {
                material.clone()
            } else {
                let scene = assets.scene_of(key.0).is_some();
                let texture = if key.0 == TextureId::WHITE {
                    None
                } else if scene {
                    scenes
                        .as_deref_mut()
                        .map(|scenes| scenes.image(key.0, images))
                } else {
                    if !drawn.images.contains_key(&key.0)
                        && let Some(image) = upload(assets, key.0, images)
                    {
                        drawn.images.insert(key.0, image);
                    }
                    drawn.images.get(&key.0).cloned()
                };
                // A texture the assets do not have yet is drawn blank for
                // now, and looked for again next time.
                let cached = texture.is_some() || key.0 == TextureId::WHITE;
                let pixels = (key.0 != TextureId::WHITE)
                    .then(|| assets.pixels(key.0))
                    .flatten();
                let material = materials.add(UiMaterial {
                    params: UiParams {
                        size: pixels.map_or(Vec2::ONE, |pixels| {
                            Vec2::new(pixels.width as f32, pixels.height as f32)
                        }),
                        shape: u32::from(pixels.is_some_and(|pixels| pixels.shape)),
                        view: u32::from(scene),
                        grey: u32::from(key.2),
                    },
                    texture,
                    additive: key.1,
                });
                if cached {
                    drawn.materials.insert(key, material.clone());
                }
                material
            };
            match drawn.runs.get_mut(at) {
                Some(run) => {
                    if run.geometry != geometry
                        && let Some(mut slot) = meshes.get_mut(&run.mesh)
                    {
                        *slot = run_mesh(&geometry);
                        run.geometry = geometry;
                    }
                    if run.key != Some(key) {
                        commands.entity(run.entity).insert(MeshMaterial3d(material));
                        run.key = Some(key);
                    }
                    if !run.shown
                        && let Ok(mut shown) = visibility.get_mut(run.entity)
                    {
                        *shown = Visibility::Inherited;
                        run.shown = true;
                    }
                }
                None => {
                    let handle = meshes.add(run_mesh(&geometry));
                    let entity = commands
                        .spawn((
                            Mesh3d(handle.clone()),
                            MeshMaterial3d(material),
                            Transform::IDENTITY,
                            RenderLayers::layer(layer),
                            // Only the screens' camera draws this layer, so culling would save nothing,
                            // and Bevy would work the box out again each time the text changes.
                            NoFrustumCulling,
                        ))
                        .id();
                    drawn.runs.push(Shown {
                        entity,
                        mesh: handle,
                        geometry,
                        key: Some(key),
                        shown: true,
                    });
                }
            }
        }
        for run in drawn.runs.iter_mut().skip(count).filter(|run| run.shown) {
            if let Ok(mut shown) = visibility.get_mut(run.entity) {
                *shown = Visibility::Hidden;
                run.shown = false;
            }
        }
    }
}

/// The probes of the Hide interface key and of the menu's page keys (`kjk
/// sim probes`, group "hide interface").
#[cfg(feature = "probes")]
pub fn hide_probes() -> sim::probe::Checks {
    use crate::settings::Action;
    use ui::input::Key;
    let fresh = || {
        Ui::new(
            Stack::new(ui::screens::open),
            None,
            ViewModel::default(),
            true,
        )
    };
    // One frame of play's keys, with `pressed` down and the screens' `keys`
    // pressed, and whether the HUD is hidden after it.
    let frame = |ui: &mut Ui, pressed: &[Action], keys: &[Key]| {
        let mut actions = crate::pad::Actions::default();
        for action in pressed {
            actions.set_pressed(*action);
        }
        let mut input = ui::input::UiInput {
            keys: keys.to_vec(),
            ..ui::input::UiInput::default()
        };
        play_keys(ui, &mut input, Some(&actions), None);
        ui.hud_hidden
    };
    let top = |ui: &Ui| ui.stack.top().map(|screen| screen.0.to_string());
    let hide = [Action::HideInterface];
    vec![
        ("the key hides the HUD and shows it again", {
            let mut ui = fresh();
            let steps = [
                frame(&mut ui, &hide, &[]),
                frame(&mut ui, &[], &[]),
                frame(&mut ui, &hide, &[]),
            ];
            sim::probe::check(
                steps == [true, true, false],
                format!("hidden after a press, a frame, a press: {steps:?}"),
            )
        }),
        ("the Escape menu shows the HUD again", {
            let mut ui = fresh();
            frame(&mut ui, &hide, &[]);
            let in_menu = frame(&mut ui, &[], &[Key::Back]);
            let menu = top(&ui);
            ui.stack.clear();
            let after = frame(&mut ui, &[], &[]);
            sim::probe::check(
                !in_menu && !after && menu.as_deref() == Some("options_in_game"),
                format!("menu {menu:?}, hidden in it {in_menu}, after it {after}"),
            )
        }),
        ("a page key opens its page and shows the HUD again", {
            let mut ui = fresh();
            frame(&mut ui, &hide, &[]);
            let hidden = frame(&mut ui, &[Action::Equipment], &[]);
            let equip = top(&ui);
            frame(&mut ui, &[Action::Character], &[]);
            let character = top(&ui);
            frame(&mut ui, &[Action::Messages], &[]);
            let messages = top(&ui);
            frame(&mut ui, &[Action::Messages], &[]);
            let closed = top(&ui);
            let pages = [equip, character, messages];
            sim::probe::check(
                !hidden
                    && pages
                        == [Some("equip"), Some("character"), Some("messages")]
                            .map(|page| page.map(str::to_string))
                    && closed.is_none(),
                format!("hidden {hidden}, pages {pages:?}, the key again {closed:?}"),
            )
        }),
        ("a conversation keeps the key from hiding the HUD", {
            let mut ui = fresh();
            ui.vm.dialog = Some(ui::vm::DialogView::default());
            let hidden = frame(&mut ui, &hide, &[]);
            sim::probe::check(!hidden, format!("hidden in a conversation {hidden}"))
        }),
    ]
}

/// The probes of the setting that says which in-game screens the player
/// may open in play (`InGameScreens`; `kjk sim probes`, group "in-game
/// screens"). With the default every screen opens. Without the menu,
/// Escape asks the game for its own menu once per press and opens nothing.
/// A screen left out opens neither from its key, nor from the HUD, nor
/// from the bar's tabs. Its key still closes it, and the other keys still
/// work.
#[cfg(feature = "probes")]
pub fn in_game_screens_probes() -> sim::probe::Checks {
    use crate::settings::Action;
    use ui::input::Key;
    let fresh = || {
        Ui::new(
            Stack::new(ui::screens::open),
            None,
            ViewModel::default(),
            true,
        )
    };
    // One frame of play's keys from `from` open (or no screen), with
    // `pressed` down and the screens' `keys` pressed. It gives the screen
    // on top after it, whether Escape asked for the game's own menu, and
    // whether Escape is still in the frame's keys.
    let frame_from =
        |from: Option<&str>, screens: Option<&InGameScreens>, pressed: &[Action], keys: &[Key]| {
            let mut ui = fresh();
            if let Some(from) = from {
                ui.stack.open(from, &ui.vm);
            }
            let mut actions = crate::pad::Actions::default();
            for action in pressed {
                actions.set_pressed(*action);
            }
            let mut input = ui::input::UiInput {
                keys: keys.to_vec(),
                ..ui::input::UiInput::default()
            };
            let asked = play_keys(&mut ui, &mut input, Some(&actions), screens);
            let top = ui.stack.top().map(|screen| screen.0.to_string());
            (top, asked, input.keys.contains(&Key::Back))
        };
    let frame = |screens: Option<&InGameScreens>, pressed: &[Action], keys: &[Key]| {
        frame_from(None, screens, pressed, keys)
    };
    // The screen each key opens on its own, from no open screen.
    let opened = |screens: Option<&InGameScreens>| -> Vec<(Action, Option<String>)> {
        HOTKEYS
            .iter()
            .map(|(action, _, _)| (*action, frame(screens, &[*action], &[]).0))
            .collect()
    };
    let named: Vec<(Action, Option<String>)> = HOTKEYS
        .iter()
        .map(|(action, _, name)| (*action, Some(name.to_string())))
        .collect();
    let default = InGameScreens::default();
    let mut no_map = InGameScreens::default();
    no_map.screens.remove(&InGameScreen::Map);
    let no_menu = InGameScreens {
        menu: false,
        ..InGameScreens::default()
    };
    // The view model with the screens that `screens` leaves out, as `step`
    // writes it.
    let vm_of = |screens: Option<&InGameScreens>| ViewModel {
        shut_screens: shut_screens(screens).map(str::to_string).collect(),
        ..ViewModel::default()
    };
    let button = |tag: &str| fmt_odyssey::gui::Control {
        tag: tag.to_string(),
        ..fmt_odyssey::gui::Control::default()
    };
    // The screen on top after the stack, with `from` open, follows the
    // intents `out` that a screen asked for (`Stack::follow`).
    let followed = |from: &str, vm: &ViewModel, out: Vec<Intent>| {
        let mut stack = Stack::new(ui::screens::open);
        stack.open(from, vm);
        let mut frame = ui::screen::Frame::default();
        stack.follow(out, vm, &mut frame);
        stack.top().map(|screen| screen.0.to_string())
    };
    vec![
        ("the default lets every key open its screen", {
            let without = opened(None);
            let with = opened(Some(&default));
            sim::probe::check(
                without == named && with == named,
                format!("without the setting {without:?}, with its default {with:?}"),
            )
        }),
        ("the default lets Escape open the menu", {
            let without = frame(None, &[], &[Key::Back]);
            let with = frame(Some(&default), &[], &[Key::Back]);
            let menu = (Some("options_in_game".to_string()), false, false);
            sim::probe::check(
                without == menu && with == menu,
                format!("without the setting {without:?}, with its default {with:?}"),
            )
        }),
        (
            "without the menu, Escape asks for the game's menu and opens nothing",
            {
                let escape = frame(Some(&no_menu), &[], &[Key::Back]);
                let quiet = frame(Some(&no_menu), &[], &[]);
                sim::probe::check(
                    escape == (None, true, false) && !quiet.1,
                    format!("Escape {escape:?}, no key {quiet:?}"),
                )
            },
        ),
        (
            "without the menu, the other keys still open their screens",
            {
                let opened = opened(Some(&no_menu));
                sim::probe::check(opened == named, format!("{opened:?}"))
            },
        ),
        (
            "a screen left out stays shut and the other keys still work",
            {
                let map = frame(Some(&no_map), &[Action::Map], &[]);
                let others = opened(Some(&no_map));
                let expected: Vec<_> = named
                    .iter()
                    .map(|(action, name)| {
                        (*action, name.clone().filter(|_| *action != Action::Map))
                    })
                    .collect();
                sim::probe::check(
                    map == (None, false, false) && others == expected,
                    format!("the map key {map:?}, every key {others:?}"),
                )
            },
        ),
        ("no screen opens from the keys of play with none allowed", {
            let opened = opened(Some(&InGameScreens::none()));
            let escape = frame(Some(&InGameScreens::none()), &[], &[Key::Back]);
            sim::probe::check(
                opened.iter().all(|(_, top)| top.is_none()) && escape == (None, true, false),
                format!("keys {opened:?}, Escape {escape:?}"),
            )
        }),
        (
            "a datapad's box opens no inventory when the inventory is left out",
            {
                let mut no_inventory = InGameScreens::default();
                no_inventory.screens.remove(&InGameScreen::Inventory);
                let mut ui = fresh();
                ui.datapad_up = Some(7);
                let mut actions = crate::pad::Actions::default();
                actions.set_pressed(Action::Journal);
                let mut input = ui::input::UiInput::default();
                play_keys(&mut ui, &mut input, Some(&actions), Some(&no_inventory));
                let top = ui.stack.top().map(|screen| screen.0.to_string());
                sim::probe::check(
                    top.as_deref() == Some("journal") && ui.datapad_up == Some(7),
                    format!("on top {top:?}, the box's datapad {:?}", ui.datapad_up),
                )
            },
        ),
        (
            "a screen left out still closes from its key, and takes no tab",
            {
                // The map open (a script opened it), and its key pressed.
                let map = frame_from(Some("map"), Some(&no_map), &[Action::Map], &[]);
                // The journal open, and the messages key pressed while the
                // messages are left out: the journal stays on top.
                let mut no_messages = InGameScreens::default();
                no_messages.screens.remove(&InGameScreen::Messages);
                let messages = frame_from(
                    Some("journal"),
                    Some(&no_messages),
                    &[Action::Messages],
                    &[],
                );
                // With the messages allowed, the same key turns the tab.
                let turned = frame_from(Some("journal"), Some(&default), &[Action::Messages], &[]);
                sim::probe::check(
                    map.0.is_none()
                        && messages.0.as_deref() == Some("journal")
                        && turned.0.as_deref() == Some("messages"),
                    format!(
                        "the map key {map:?}, messages left out {messages:?}, allowed {turned:?}"
                    ),
                )
            },
        ),
        ("the HUD's clicks open only the screens allowed", {
            // Each click `step` sends through `hud_click`: the minimap (as
            // its own click and as `@hud:minimap`), the menu buttons, the
            // leader's portrait (`@hud:open:character`) and kjk's menu.
            use ui::bus::HudAction;
            use ui::hud_layer::Click;
            let names = [
                "character",
                "inventory",
                "equip",
                "abilities",
                "party",
                "journal",
                "options_in_game",
            ];
            let clicks = || {
                let mut clicks = vec![Click::Map, Click::Hud(HudAction::Minimap)];
                clicks.extend(
                    names
                        .iter()
                        .map(|name| Click::Hud(HudAction::Open(name.to_string()))),
                );
                clicks
            };
            let decide = |screens: Option<&InGameScreens>| -> Vec<HudClick> {
                clicks()
                    .iter()
                    .map(|click| hud_click(screens, click))
                    .collect()
            };
            let opens: Vec<HudClick> = ["map", "map"]
                .iter()
                .chain(names.iter())
                .map(|name| HudClick::Open(name.to_string()))
                .collect();
            let without = decide(None);
            let with = decide(Some(&default));
            let none = decide(Some(&InGameScreens::none()));
            let map_out = decide(Some(&no_map));
            let menu_out = decide(Some(&no_menu));
            let mut none_expected = vec![HudClick::Silent; opens.len() - 1];
            none_expected.push(HudClick::AskMenu);
            let mut map_expected = opens.clone();
            map_expected[0] = HudClick::Silent;
            map_expected[1] = HudClick::Silent;
            let mut menu_expected = opens.clone();
            if let Some(last) = menu_expected.last_mut() {
                *last = HudClick::AskMenu;
            }
            // A screen with no key opens. A click that opens no screen is
            // left to `step`.
            let store = hud_click(
                Some(&InGameScreens::none()),
                &Click::Hud(HudAction::Open("store".to_string())),
            );
            let other = hud_click(Some(&InGameScreens::none()), &Click::Solo);
            sim::probe::check(
                without == opens
                    && with == opens
                    && none == none_expected
                    && map_out == map_expected
                    && menu_out == menu_expected
                    && store == HudClick::Open("store".to_string())
                    && other == HudClick::Other,
                format!(
                    "without {without:?}, default {with:?}, none {none:?}, no map {map_out:?}, no menu {menu_out:?}, a store {store:?}, solo {other:?}"
                ),
            )
        }),
        ("the HUD hides its buttons for the screens left out", {
            use ui::screens::hud;
            let hidden = |vm: &ViewModel, tag: &str| hud::state(&button(tag), vm).hidden;
            let tags = ["BTN_MAP", "BTN_JOU", "BTN_OPT"];
            let shown = |vm: &ViewModel| tags.map(|tag| hidden(vm, tag));
            let all = shown(&vm_of(None));
            let map_menu = vm_of(Some(&InGameScreens {
                menu: false,
                ..no_map.clone()
            }));
            let left_out = shown(&map_menu);
            // The minimap and the leader's portrait stay shown, but no
            // longer light up (`hud::opens_shut` keeps them from the hover).
            let quiet = ["LBL_MAPBORDER", "BTN_CHAR1", "BTN_OPT"]
                .map(|tag| hud::opens_shut(tag, &map_menu));
            let character_out = vm_of(Some(&InGameScreens {
                screens: [InGameScreen::Character].into_iter().collect(),
                ..InGameScreens::default()
            }));
            let portrait = hud::opens_shut("BTN_CHAR1", &character_out);
            // A click on the place of a button hidden for a screen left out
            // finds no button, so it is not eaten as a click on the HUD
            // (`menu_button_at`). The options button is still found with
            // kjk's menu left out, because its click asks for the game's
            // menu. Three buttons sit side by side, 10 pixels wide each.
            let gui = fmt_odyssey::gui::Gui {
                tag: "top".to_string(),
                extent: fmt_odyssey::gui::Rect::default(),
                border: None,
                color: None,
                alpha: None,
                controls: ["BTN_MAP", "BTN_JOU", "BTN_OPT"]
                    .iter()
                    .enumerate()
                    .map(|(n, tag)| fmt_odyssey::gui::Control {
                        extent: fmt_odyssey::gui::Rect {
                            left: n as i32 * 10,
                            top: 0,
                            width: 10,
                            height: 10,
                        },
                        ..button(tag)
                    })
                    .collect(),
                unread: Vec::new(),
            };
            let found = |vm: &ViewModel| {
                [[5.0, 5.0], [15.0, 5.0], [25.0, 5.0]]
                    .map(|point| hud::menu_button_at(&gui, vm, point))
            };
            let found_all = found(&vm_of(None));
            let found_left_out = found(&map_menu);
            sim::probe::check(
                all == [false, false, false]
                    && left_out == [true, false, false]
                    && quiet == [true, false, false]
                    && !portrait
                    && hud::opens_shut("BTN_CHAR1", &vm_of(Some(&InGameScreens::none())))
                    && found_all == [Some("map"), Some("journal"), Some("options_in_game")]
                    && found_left_out == [None, Some("journal"), Some("options_in_game")],
                format!(
                    "hidden by default {all:?}, with the map and menu left out {left_out:?}, quiet {quiet:?}, the portrait with only the character allowed {portrait}, buttons found by default {found_all:?}, with the map and menu left out {found_left_out:?}"
                ),
            )
        }),
        (
            "the journal's Messages button opens no messages left out",
            {
                let mut no_messages = InGameScreens::default();
                no_messages.screens.remove(&InGameScreen::Messages);
                let run = |vm: &ViewModel| {
                    let mut journal = ui::screens::journal::Journal::default();
                    let mut out = Vec::new();
                    journal.press("BTN_MESSAGES", vm, &mut out);
                    let hidden = journal.state(&button("BTN_MESSAGES"), vm).hidden;
                    (followed("journal", vm, out), hidden)
                };
                let allowed = run(&vm_of(Some(&default)));
                let shut = run(&vm_of(Some(&no_messages)));
                sim::probe::check(
                    allowed == (Some("messages".to_string()), false)
                        && shut == (Some("journal".to_string()), true),
                    format!("allowed {allowed:?}, left out {shut:?}"),
                )
            },
        ),
        (
            "the abilities page's Action bar button opens no setup left out",
            {
                let mut no_bar = InGameScreens::default();
                no_bar.screens.remove(&InGameScreen::ActionBar);
                let run = |vm: &ViewModel| {
                    let mut abilities = ui::screens::pages::Abilities::default();
                    let mut out = Vec::new();
                    abilities.press("BTN_ACTIONBAR", vm, &mut out);
                    let hidden = abilities.state(&button("BTN_ACTIONBAR"), vm).hidden;
                    (followed("abilities", vm, out), hidden)
                };
                let allowed = run(&vm_of(Some(&default)));
                let shut = run(&vm_of(Some(&no_bar)));
                sim::probe::check(
                    allowed == (Some(ActionBar::NAME.to_string()), false)
                        && shut == (Some("abilities".to_string()), true),
                    format!("allowed {allowed:?}, left out {shut:?}"),
                )
            },
        ),
        (
            "Back on the action bar setup closes it when the abilities are left out",
            {
                let mut no_abilities = InGameScreens::default();
                no_abilities.screens.remove(&InGameScreen::Abilities);
                let run = |vm: &ViewModel| {
                    let mut setup = ActionBar::default();
                    let mut out = Vec::new();
                    setup.key(ui::input::Key::Back, vm, &mut out);
                    followed(ActionBar::NAME, vm, out)
                };
                let allowed = run(&vm_of(Some(&default)));
                let shut = run(&vm_of(Some(&no_abilities)));
                // A swap to the abilities page that a screen asks for is
                // refused in the stack, whichever screen asks.
                let swap = followed(
                    ActionBar::NAME,
                    &vm_of(Some(&no_abilities)),
                    vec![Intent::Swap("abilities")],
                );
                sim::probe::check(
                    allowed == Some("abilities".to_string())
                        && shut.is_none()
                        && swap == Some(ActionBar::NAME.to_string()),
                    format!("allowed {allowed:?}, left out {shut:?}, a swap {swap:?}"),
                )
            },
        ),
        ("a held Escape asks for the game's menu once per press", {
            // The keyboard's own presses go through `ui_input::gather`, as
            // in `step`. Frames: the press, three repeats from the
            // operating system, the release, a second press, then its
            // release. Each frame's keys then go to `play_keys`.
            use bevy::ecs::system::SystemState;
            use bevy::input::keyboard::{Key as Logical, KeyboardInput};
            use bevy::input::mouse::MouseWheel;
            let mut world = World::new();
            world.init_resource::<Messages<KeyboardInput>>();
            world.init_resource::<Messages<MouseWheel>>();
            let mut readers: SystemState<(
                MessageReader<KeyboardInput>,
                MessageReader<MouseWheel>,
            )> = SystemState::new(&mut world);
            let mut held = crate::ui_input::Held::default();
            let mut ui = fresh();
            let frames = [
                Some((bevy::input::ButtonState::Pressed, false)),
                Some((bevy::input::ButtonState::Pressed, true)),
                Some((bevy::input::ButtonState::Pressed, true)),
                Some((bevy::input::ButtonState::Pressed, true)),
                Some((bevy::input::ButtonState::Released, false)),
                Some((bevy::input::ButtonState::Pressed, false)),
                Some((bevy::input::ButtonState::Released, false)),
            ];
            let asked: Vec<bool> = frames
                .iter()
                .map(|event| {
                    if let Some((state, repeat)) = event {
                        world.write_message(KeyboardInput {
                            key_code: KeyCode::Escape,
                            logical_key: Logical::Escape,
                            state: *state,
                            text: None,
                            repeat: *repeat,
                            window: Entity::PLACEHOLDER,
                        });
                    }
                    world.resource_mut::<Messages<KeyboardInput>>().update();
                    let Ok((mut typed, mut wheel)) = readers.get_mut(&mut world) else {
                        return false;
                    };
                    let mut input = crate::ui_input::gather(
                        None,
                        None,
                        &mut typed,
                        &mut wheel,
                        None,
                        None,
                        None,
                        Vec2::ZERO,
                        0.0,
                        &mut held,
                        &mut None,
                        crate::input_devices::Reading::ALL,
                    );
                    let actions = crate::pad::Actions::default();
                    play_keys(&mut ui, &mut input, Some(&actions), Some(&no_menu))
                })
                .collect();
            sim::probe::check(
                asked == [true, false, false, false, false, true, false]
                    && ui.stack.top().is_none(),
                format!("asked {asked:?}, on top {:?}", ui.stack.top()),
            )
        }),
        ("the bar's tabs pass over the screens left out", {
            use ui::screens::tabs;
            let shut = vm_of;
            let without = shut(None);
            let all = shut(Some(&default));
            let map_menu = shut(Some(&InGameScreens {
                menu: false,
                ..no_map.clone()
            }));
            let none = shut(Some(&InGameScreens::none()));
            // The shoulders from the journal and from the equipment, and the
            // map's and the options' buttons from the journal.
            let swaps = |vm: &ViewModel| {
                let mut next = Vec::new();
                tabs::key(Key::NextTab, "journal", vm, &mut next);
                let mut back = Vec::new();
                tabs::key(Key::PrevTab, "equip", vm, &mut back);
                let mut map = Vec::new();
                tabs::press("BTN_MAP", "journal", vm, &mut map);
                let mut options = Vec::new();
                tabs::press("BTN_OPT", "journal", vm, &mut options);
                let swapped = |out: &[ui::intent::Intent]| {
                    out.iter().find_map(|intent| match intent {
                        ui::intent::Intent::Swap(screen) => Some(*screen),
                        _ => None,
                    })
                };
                [
                    swapped(&next),
                    swapped(&back),
                    swapped(&map),
                    swapped(&options),
                ]
            };
            let open = swaps(&without);
            let left_out = swaps(&map_menu);
            let alone = swaps(&none);
            // The map's button and icon hidden, the journal's shown.
            let hidden = |tag| tabs::state(tag, "journal", &map_menu).is_some_and(|s| s.hidden);
            let buttons = [
                hidden("BTN_MAP"),
                hidden("LBLH_MAP"),
                hidden("BTN_OPT"),
                hidden("BTN_JOU"),
            ];
            sim::probe::check(
                without.shut_screens.is_empty()
                    && all.shut_screens.is_empty()
                    && map_menu.shut_screens == ["map", "options_in_game"]
                    && none.shut_screens.len() == HOTKEYS.len() + 1
                    && open
                        == [
                            Some("map"),
                            Some("options_in_game"),
                            Some("map"),
                            Some("options_in_game"),
                        ]
                    && left_out == [Some("equip"), Some("journal"), None, None]
                    && alone == [None, None, None, None]
                    && buttons == [true, true, true, false],
                format!(
                    "shut {:?}, swaps without the setting {open:?}, with the map and menu left out {left_out:?}, with none {alone:?}, hidden {buttons:?}",
                    map_menu.shut_screens
                ),
            )
        }),
    ]
}

/// The probes of the choice between a live and a resting world beside a
/// docked menu (`kjk sim probes`, group "world beside a menu"). The last
/// ones check that the graphics menu holds the world of a game played
/// alone, with the "Keep these settings?" box over it too, and never the
/// world of a game others can join.
#[cfg(feature = "probes")]
pub fn world_rest_probes() -> sim::probe::Checks {
    const NOW: Stamp = Stamp {
        revision: 1,
        window: (1920.0, 1080.0),
    };
    let start = |slow: bool| WorldRest {
        slow,
        stamp: NOW,
        drew_last: true,
        ..WorldRest::default()
    };
    // Each frame of `ms` milliseconds draws the world. The world is live
    // after each of them, or not.
    let run = |rest: &mut WorldRest, ms: &[f32], timing: bool, settling: bool| -> Vec<bool> {
        ms.iter()
            .map(|ms| {
                rest.note_frame(
                    ms / 1000.0,
                    NOW,
                    true,
                    &crate::graphics_guard::Measuring { timing, settling },
                );
                let live = rest.judge();
                rest.drew_last = true;
                live
            })
            .collect()
    };
    let first_rest = |lives: &[bool]| lives.iter().position(|live| !live);
    let first_live = |lives: &[bool]| lives.iter().position(|live| *live);
    let playing = ViewModel {
        hud: Some(Default::default()),
        ..ViewModel::default()
    };
    let mut graphics = Stack::new(ui::screens::open);
    graphics.open("options_graphics", &playing);
    let mut keep = Stack::new(ui::screens::open);
    keep.open("options_graphics", &playing);
    keep.open(ui::screens::keep_settings::KEEP_SETTINGS, &playing);
    let mut none = Stack::new(ui::screens::open);
    none.open("computer", &playing);
    let holds = |hosting: bool, stack: &Stack| crate::sim_host::menu_holds_world(hosting, stack);
    let mut checks = vec![
        ("a resize keeps a still before a press stops the drawing", {
            let mut rest = WorldRest {
                resting: true,
                ..start(true)
            };
            let resized = rest.rest_frame(0.016, false, false, (false, false), (false, true));
            let pressed = rest.rest_frame(0.016, false, true, (false, false), (false, false));
            sim::probe::check(
                resized == (true, true, false) && pressed == (false, false, true),
                format!(
                    "drawn, kept and still shown after the resize {resized:?}, under the press {pressed:?}"
                ),
            )
        }),
        ("a world drawn in 20 ms stays live", {
            let lives = run(&mut start(false), &[20.0; 120], false, false);
            sim::probe::check(
                first_rest(&lives).is_none(),
                format!("first frame at rest {:?}", first_rest(&lives)),
            )
        }),
        ("a world drawn in 70 ms rests within 0.5 seconds", {
            let lives = run(&mut start(false), &[70.0; 30], false, false);
            let at = first_rest(&lives);
            sim::probe::check(
                at.is_some_and(|at| (LEAST_LIVE_FRAMES - 1..=8).contains(&at)),
                format!("rests after frame {at:?}"),
            )
        }),
        ("one frame of 500 ms among frames of 20 ms keeps it live", {
            let mut ms = vec![20.0; 60];
            ms[10] = 500.0;
            ms[0] = 500.0;
            let lives = run(&mut start(false), &ms, false, false);
            sim::probe::check(
                first_rest(&lives).is_none(),
                format!("first frame at rest {:?}", first_rest(&lives)),
            )
        }),
        ("frames that wait for shaders are not judged", {
            let mut rest = start(false);
            let mut lives = run(&mut rest, &[400.0; 10], false, true);
            lives.extend(run(&mut rest, &[20.0; 30], false, false));
            sim::probe::check(
                first_rest(&lives).is_none(),
                format!("first frame at rest {:?}", first_rest(&lives)),
            )
        }),
        ("a world drawn in 35 ms stays as it is, live or resting", {
            let live = run(&mut start(false), &[35.0; 60], false, false);
            let resting = run(&mut start(true), &[35.0; 60], true, false);
            sim::probe::check(
                first_rest(&live).is_none() && first_live(&resting).is_none(),
                format!(
                    "a live world first rests at {:?}, a resting one first goes live at {:?}",
                    first_rest(&live),
                    first_live(&resting)
                ),
            )
        }),
        (
            "a resting world timed at 25 ms goes live, and not untimed",
            {
                let untimed = run(&mut start(true), &[25.0; 60], false, false);
                let timed = run(&mut start(true), &[25.0; 30], true, false);
                sim::probe::check(
                    first_live(&untimed).is_none() && first_live(&timed) == Some(LIVE_FRAMES - 1),
                    format!(
                        "untimed it goes live at {:?}, timed at {:?}",
                        first_live(&untimed),
                        first_live(&timed)
                    ),
                )
            },
        ),
        (
            "a world that slows from 20 to 45 ms rests, and goes live under 30 ms",
            {
                let mut rest = start(false);
                let fast = run(&mut rest, &[20.0; 30], false, false);
                let slow = run(&mut rest, &[45.0; 30], false, false);
                let between = run(&mut rest, &[32.0; 30], true, false);
                let faster = run(&mut rest, &[28.0; 30], true, false);
                sim::probe::check(
                    first_rest(&fast).is_none()
                        && first_rest(&slow).is_some()
                        && first_live(&between).is_none()
                        && first_live(&faster).is_some(),
                    format!(
                        "at 20 ms it rests at {:?}, at 45 ms at {:?}; at 32 ms it goes live at {:?}, at 28 ms at {:?}",
                        first_rest(&fast),
                        first_rest(&slow),
                        first_live(&between),
                        first_live(&faster)
                    ),
                )
            },
        ),
        (
            "the costs at rest make the world live, but not under the settings timed slow",
            {
                let measured = |slow_at| {
                    let mut rest = WorldRest {
                        slow_at,
                        costs: vec![0.004; 3],
                        fresh: 3,
                        menu: 0.016,
                        ..start(true)
                    };
                    rest.judge()
                };
                let same = measured(Some(NOW));
                let other = measured(Some(Stamp {
                    revision: NOW.revision - 1,
                    ..NOW
                }));
                sim::probe::check(
                    !same && other,
                    format!("live under the settings timed slow {same}, under others {other}"),
                )
            },
        ),
    ];
    checks.extend([
        (
            "the graphics menu holds the world of a game played alone",
            sim::probe::check(
                holds(false, &graphics) && holds(false, &keep),
                format!(
                    "the menu {}, with the keep box {}",
                    holds(false, &graphics),
                    holds(false, &keep)
                ),
            ),
        ),
        (
            "no menu holds the world of a game others can join",
            sim::probe::check(
                !holds(true, &graphics) && !holds(true, &keep),
                format!(
                    "the menu {}, with the keep box {}",
                    holds(true, &graphics),
                    holds(true, &keep)
                ),
            ),
        ),
        (
            "a computer's screen leaves the world live",
            sim::probe::check(
                !holds(false, &none),
                format!("held {}", holds(false, &none)),
            ),
        ),
    ]);
    checks
}
