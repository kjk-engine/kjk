//! The editor's state: the project being edited, the scene drawn from it,
//! the collision built from it, and the `edit` commands that change it.
//! The panels, the gizmo and the asset picker (`ui`) turn clicks and keys
//! into these commands and edits.
//!
//! The scene is drawn again from the project after edits (`redraw`): the
//! area's resolver with the edited GIT over it, the module's scene made
//! from it as `kjk module` makes it, then the Jedi Academy props, the
//! collision boxes and the markers added. While an object is being moved,
//! its marker and its model move at once (`follow`), and the redraw waits
//! until the edits stop for a moment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::module::ModuleIr;
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::prelude::*;
use console::DumpFacts;
use fmt_odyssey::ResType;
use studio_core::editor::{ADDABLE, EDITABLE};
use studio_core::{
    BoxRole, Change, CollisionBox, Edit, Editor, Fixture, GitEntry as Entry, Kind, Light,
    LightKind, Prop, Target, agent_link, mod_files,
};
use vfs::Game;
use vfs::resolver::{Layer, Location, Rank, Resolver};

use kjk_game::project_props::{self, PropModel};
use kjk_game::scene::{
    ActiveScenes, FlyCamera, PrimaryScene, SceneModel, game_to_bevy, set_primary_scene_commands,
    set_primary_scene_world,
};
use kjk_game::viewer::{LoadedScene, Placed, ResolverSource};

mod commands;
mod facts;
mod save;
mod scene_build;
mod scripts;

pub(crate) use commands::*;
pub(crate) use facts::*;
pub(crate) use save::*;
pub(crate) use scene_build::*;
pub(crate) use scripts::*;

/// How many frames without an edit before the scene is drawn again.
const SETTLE_FRAMES: u32 = 12;
/// How far one press of an arrow key moves the selection, metres.
pub(crate) const STEP_M: f32 = 0.25;
/// How far one press of `[` or `]` turns it, degrees.
pub(crate) const TURN_DEG: f32 = 15.0;
/// How far a marker sits above its object's origin, metres.
pub(crate) const MARKER_RISE: f32 = 0.35;
/// The size a new collision box starts at, metres: a ledge.
const NEW_BOX: [f32; 3] = [2.0, 1.0, 0.3];
/// How far the camera stands from the first thing of a mod, metres.
const FIRST_VIEW_M: f32 = 3.0;
/// How far ahead of the camera something is placed when nothing is under
/// the screen's centre, metres.
const PLACE_AHEAD_M: f32 = 4.0;

/// Everything the editor starts from, made before the window opens
/// (`main`).
pub struct EditSetup {
    /// The project as its folder holds it, or as it was just made.
    pub project: studio_core::Project,
    pub game: Game,
    /// The install's resolver with the module's archives and the project's
    /// mod-folder layer mounted through its ephemeral profile.
    pub resolver: Resolver,
    /// Opened install through the project's profile (re-opened after save so
    /// caches refresh, plan section 5.6); `None` in proving-ground mode.
    pub install: Option<std::sync::Arc<kjk_game::installs::Install>>,
    /// True when running on the install-free synthetic proving ground (`course`).
    pub proving_ground: bool,
    /// Jedi Academy's archives, for props; `None` without the game.
    pub ja: Option<vfs::ja::JaStack>,
    /// The install's placeable and creature templates, and Jedi Academy's
    /// map objects.
    pub placeables: Vec<String>,
    pub creatures: Vec<String>,
    pub models: Vec<String>,
    /// Jedi Academy's effect files (`effects/**/*.efx`), for its ambient
    /// effects (`studio_core::effects`).
    pub effects: Vec<String>,
    /// The install's compiled scripts and item templates, for the scripts
    /// and items an object's template names.
    pub scripts: Vec<String>,
    /// The game's routines, from its `nwscript.nss`, for the script viewer.
    pub catalog: Option<script_ncs::Catalog>,
    /// What `nwscript.nss` says of each routine (`catalog::notes`).
    pub notes: BTreeMap<String, String>,
    /// The install's talk table (`dialog.tlk`), for the game's lines of a
    /// conversation.
    pub talk: Option<std::sync::Arc<fmt_odyssey::tlk::Tlk>>,
    pub items: Vec<String>,
    /// The install's door templates (`.utd`).
    pub doors: Vec<String>,
    /// The install's modules, which a door or a trigger can lead to.
    pub modules: Vec<String>,
    /// The globals scripts may keep (`globalcat.2da`): each one's name and
    /// type (`number`, `boolean`, `string`, `location`).
    pub globals: Vec<(String, String)>,
    /// The install's waypoint, trigger, sound and store templates.
    pub waypoints: Vec<String>,
    pub triggers: Vec<String>,
    pub sounds: Vec<String>,
    pub stores: Vec<String>,
    /// The install's encounter templates (`.ute`).
    pub encounters: Vec<String>,
    /// The install's rooms, for a new map (`LibraryRoom`).
    pub rooms: Vec<LibraryRoom>,
    /// The Jedi Academy sky boxes a new map can show
    /// (`kjk_game::ja_made::sky_boxes`); none without Jedi Academy.
    pub ja_skies: Vec<String>,
    /// The folder of the fitted lights' rule data (`data/lights`), which an
    /// installed level's built-in lights and bake rules are read from: the one
    /// `KJK_LIGHT_DATA` names, else the kjk checkout this program was built in.
    /// `None` when neither is found.
    pub light_data: Option<PathBuf>,
    /// What the game was opened without, when kjk could not load all of it.
    pub left_out: Option<LeftOut>,
    /// The bakes of the fitted lights found for this area (`kjk
    /// detail-bake`): each folder of baked lightmaps, for the Baked view.
    pub bakes: Vec<PathBuf>,
    /// The `kjk` that `edit play` and `edit audit` start: the one beside
    /// this program.
    pub program: PathBuf,
    /// Whether that `kjk` has the verbs that check and measure (its
    /// `probes` feature, a build from source): the containment audit and
    /// the bake. A player's build, as a release package holds, has not.
    pub tools: bool,
    /// What the files of the mod have that Studio can show.
    pub shown: studio_core::Shown,
}

impl EditSetup {
    /// The things of `kind` that a record of the mod makes or changes. Studio
    /// shows them and does not change them, because the record would change
    /// them again when the game loads.
    pub(crate) fn of_records(&self, kind: ResType) -> impl Iterator<Item = &studio_core::Thing> {
        (self.shown.things.iter())
            .filter(move |thing| thing.kind == kind && thing.file.starts_with("records/"))
    }

    /// The file of records that makes or changes `name`.
    pub(crate) fn record_file(&self, kind: ResType, name: &str) -> Option<&str> {
        (self.of_records(kind))
            .find(|thing| thing.name.eq_ignore_ascii_case(name))
            .map(|thing| thing.file.as_str())
    }
}

/// Why the audit and the bake are not there with a player's build of kjk.
pub(crate) const NO_TOOLS: &str = "Unavailable: adjacent kjk binary lacks editor tools \
                                   (bake/audit). Use the SDK package or build from \
                                   source.";

/// What Studio opened the game without, because kjk could not load it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub why: String,
    /// The scripts, records, textures and models of the project.
    pub files: bool,
    /// The mods of the chosen profile, and the mods that the project needs.
    pub mods: bool,
}

/// Reference to a room cut out of a Jedi Academy level (`ja/cuts/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JaCutRef {
    pub level: String,
    pub room: String,
}

/// A room of the install that a new map can place: its model, where its
/// own area's layout places it, and that area.
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryRoom {
    pub model: String,
    pub from: [f32; 3],
    pub area: String,
    /// The Jedi Academy room the model is built from, for a room the
    /// project cut from a Jedi Academy level.
    pub ja: Option<JaCutRef>,
    /// The folder of the other project whose cuts the room was built from,
    /// for a room the project being edited did not cut. Saving a map that
    /// places such a room copies the level's cuts into the project
    /// (`copy_cuts`).
    pub ja_from: Option<PathBuf>,
}

/// What the editor found of the navigation mesh it drew.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NavFacts {
    pub(crate) faces: usize,
    pub(crate) islands: usize,
    pub(crate) portals: usize,
    /// Where routes are counted from: a new map's entry, else the largest
    /// island.
    pub(crate) from: &'static str,
    /// Faces of other islands than that one.
    pub(crate) apart: usize,
    /// Whether a new map's entry stands on no face of the mesh (routes are
    /// then counted from the largest island).
    pub(crate) entry_off: bool,
    /// Each link between floors (`AreaFile::links`), in order: validation
    /// details (minimum running speed and D6 speed warning), else why blocked.
    pub(crate) links: Vec<Result<studio_core::nav::LinkCheck, String>>,
    /// Faces of other islands that the links lead to from the one routes
    /// are counted from.
    pub(crate) by_links: usize,
}

/// A room's level as its stored lightmaps show it, about as `kjk
/// detail-bake` measures it: `original` is the mean of their texels' levels,
/// and `lit` the same mean with each texel counted by its own level. The
/// bake counts only the texels a surface covers; this counts every texel
/// of the room's lightmaps, so it is a guide.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RoomMeasure {
    pub(crate) room: String,
    pub(crate) original: f32,
    pub(crate) lit: f32,
}

/// Each room's level from the lightmaps of `scene` (`RoomMeasure`).
fn measure_rooms(scene: &LoadedScene) -> Vec<RoomMeasure> {
    use asset_odyssey::texture::Encoding;
    let luma = |texture: &asset_odyssey::texture::TextureIr| -> Option<Vec<f32>> {
        // Its first level no wider or taller than 128 texels.
        let size = |level: usize| {
            (
                (texture.width as usize >> level).max(1),
                (texture.height as usize >> level).max(1),
            )
        };
        let level = (0..texture.mips.len())
            .find(|&level| size(level).0.max(size(level).1) <= 128)
            .or(texture.mips.len().checked_sub(1))?;
        let (width, height) = size(level);
        let data = &texture.mips[level];
        let rgba = match texture.encoding {
            Encoding::Rgba8 => data.clone(),
            Encoding::Rgba16Float => asset_odyssey::lightmap::decode_rgba16f(data, width, height)?,
            Encoding::Bc1 | Encoding::Bc1Holes => {
                fmt_odyssey::dxt::decode(data, width, height, false)?
            }
            Encoding::Bc3 => fmt_odyssey::dxt::decode(data, width, height, true)?,
        };
        Some(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .take(width * height)
                .map(|[r, g, b, _]| {
                    (0.2126 * f32::from(*r) + 0.7152 * f32::from(*g) + 0.0722 * f32::from(*b))
                        / 255.0
                })
                .collect(),
        )
    };
    let mut out = Vec::new();
    for room in &scene.rooms {
        let Some(model) = room.model.and_then(|model| scene.models.get(model)) else {
            continue;
        };
        let names: std::collections::BTreeSet<&String> = model
            .ir
            .meshes
            .iter()
            .filter_map(|mesh| mesh.lightmap.as_ref())
            .collect();
        let (mut sum, mut squares, mut count) = (0.0f64, 0.0f64, 0usize);
        for name in names {
            let Some(levels) = scene.textures.get(name.as_str()).and_then(luma) else {
                continue;
            };
            for level in levels {
                sum += f64::from(level);
                squares += f64::from(level * level);
                count += 1;
            }
        }
        if count > 0 {
            out.push(RoomMeasure {
                room: room.name.to_ascii_lowercase(),
                original: (sum / count as f64) as f32,
                lit: (squares / sum.max(1e-9)) as f32,
            });
        }
    }
    out
}

/// The rooms' copies by their name, their model, and how far they moved
/// and turned (each as bits).
type MadeRooms = BTreeMap<(String, String, [u32; 4], bool), Vec<(String, ResType, Vec<u8>)>>;

/// What a scene's drawing placed for each thing the project holds.
#[derive(Default)]
pub(crate) struct Drawn {
    /// Each target's own model roots (not attached ones). Its marker is an
    /// icon over the view (`markers`), not a model of the scene.
    pub(crate) things: Vec<(Target, Vec<usize>)>,
    /// The collision overlay's model, when drawn.
    pub(crate) overlay: Option<usize>,
    /// Each new map room's yaw as its copy was drawn turned: a room turned
    /// since is shown turned by the difference (`follow`).
    pub(crate) room_yaws: Vec<f32>,
}

/// One of the game's tables, as `EditorState::table` keeps it.
pub(crate) type Table = std::sync::Arc<fmt_odyssey::twoda::TwoDa>;

/// Where a running audit's output arrives, or why it did not start.
type AuditResult = std::sync::Arc<std::sync::Mutex<Option<Result<std::process::Output, String>>>>;

/// What a drawing shows of the editor's state: how many changes there
/// have been, whether the collision, the navigation mesh and the rooms' echo
/// are drawn, the lighting (`EditorState::shown_lights`), and whether the
/// rooms are measured from it.
type DrawWanted = (
    u64,
    bool,
    (bool, bool, Option<(usize, bool)>),
    (kjk_game::light_mode::Mode, Option<PathBuf>, bool),
    bool,
    bool,
);

/// The editor's state.
#[derive(Resource)]
pub struct EditorState {
    /// A number of its own for each project and level that Studio opens.
    pub(crate) session: u64,
    /// How the last work of each kind ended, for an AI that waits for it.
    pub(crate) ended: BTreeMap<crate::run::Job, Result<String, String>>,
    pub(crate) setup: EditSetup,
    /// The edits are made here.
    pub editor: Editor,
    /// Unified command bus shared by GUI, `--cmds`, and AI access.
    pub bus: studio_core::bus::CommandBus,
    pub(crate) drawn: Drawn,
    pub(crate) built: u64,
    /// The editor's count of changes after the last edit that only moved
    /// or turned things the drawing follows (`follows`), when every change
    /// since the scene was drawn was such an edit. The scene is then not
    /// drawn again: `follow` has put each moved thing where it now is.
    followed: u64,
    /// Frames since the last edit.
    pub(crate) quiet: u32,
    /// Whether a headless Studio rests now, drawing nothing (`rest`).
    pub(crate) resting: bool,
    /// The process's memory footprint now and its highest since Studio
    /// started, in megabytes (`memory::note`).
    pub(crate) memory_mb: (u64, u64),
    pub(crate) prop_models: BTreeMap<String, Result<PropModel, String>>,
    /// The lamps the asset picker offers (`lamps`), found a few models a
    /// frame.
    pub(crate) lamp_library: crate::lamps::LampLibrary,
    /// Whether each creature template of the area has a conversation, and
    /// whether it updates the journal (`markers::creature_talks`), read when
    /// the scene is drawn.
    pub(crate) creature_talks: BTreeMap<String, Option<bool>>,
    /// The rooms' copies made so far (`studio_core::map::room_copy`).
    made_rooms: MadeRooms,
    collision: Option<(u64, collision_odyssey::ModuleCollision)>,
    /// The count of changes at which the collision did not build, so it is
    /// not tried again every frame (`walls`).
    walls_failed: Option<u64>,
    /// The level as it stands still for the listener (`standing`), the count
    /// of changes it was built at, and whether its doors are open.
    standing: Option<((u64, bool), std::sync::Arc<kjk_game::sound::Standing>)>,
    pub(crate) show_collision: bool,
    shown_collision: bool,
    /// Viewer mode: the window draws only the view, with no panel, marker,
    /// gizmo or editor overlay, for looking at a level as the game draws
    /// it. `viewer_since` says when it was turned on, for its hint.
    pub(crate) viewer: bool,
    shown_viewer: bool,
    pub(crate) viewer_since: Option<std::time::Instant>,
    /// How the view lights the rooms (`kjk_game::light_mode::Mode`), the bake the
    /// Baked view shows, and whether the lights are drawn; with what the
    /// scene was last drawn with.
    pub(crate) light_view: kjk_game::light_mode::Mode,
    pub(crate) bake: Option<PathBuf>,
    pub(crate) show_lights: bool,
    /// The Lighting that Play starts kjk with (`play_lighting`): `classic`,
    /// `enhanced` or `baked`, or `None` for the game's own options.
    pub(crate) play_lighting: Option<&'static str>,
    /// Each kind of fitting the editor changed, as the light data held it
    /// before: what the view shows again when the change is undone.
    pub(crate) kind_originals: BTreeMap<studio_core::area::KindKey, Option<studio_core::LightKind>>,
    /// The module's bake as `bake.toml` says it, the levels its file held
    /// when the editor opened (or last saved), each room's level from its
    /// stored lightmaps (measured once, when the Room levels window first
    /// opens), and whether that window is open.
    pub(crate) bake_entry: studio_core::levels::BakeEntry,
    pub(crate) levels_original: BTreeMap<String, f32>,
    pub(crate) room_measures: Option<Vec<RoomMeasure>>,
    pub(crate) show_levels: bool,
    /// Whether the Sky window is shown, and its changes (`sky`).
    pub(crate) show_sky: bool,
    pub(crate) show_far_haze: bool,
    pub(crate) far_haze: Option<crate::far_haze::Draft>,
    /// Whether the Heat and the Eyes window are shown, and the changes of the
    /// look file that they share (`look_tables`).
    pub(crate) show_heat: bool,
    pub(crate) show_eyes: bool,
    pub(crate) look_draft: Option<crate::look_tables::Draft>,
    pub(crate) sky_draft: Option<crate::sky::SkyDraft>,
    pub(crate) sky_lanes: crate::sky::lanes::Chosen,
    pub(crate) suns_now: kjk_game::sky_now::Suns,
    /// Why each of the project's scripts did not compile at the last save,
    /// by name, and how many times they have been compiled, so the script
    /// viewer reads them again.
    pub(crate) script_errors: BTreeMap<String, String>,
    /// What of the area's sky file the shown bake was not made for
    /// (`watch_bake_sky`).
    pub(crate) bake_misfit: Option<String>,
    pub(crate) script_round: u32,
    /// The look at the files of the project (`problems`).
    pub(crate) look: crate::problems::Look,
    /// The scripts written in the script viewer, by name, as they are being
    /// edited (`script_edit`), and the names of the scripts in the
    /// project's folder.
    pub(crate) drafts: BTreeMap<String, crate::script_edit::Draft>,
    pub(crate) project_scripts: std::collections::BTreeSet<String>,
    /// The names of the scripts that came along with objects from other
    /// levels (`Project::brought`), as they were when the scripts were last
    /// counted as changed (`script_round`).
    brought: std::collections::BTreeSet<String>,
    /// A script being tried (`script try`), and how the last try went.
    pub(crate) script_try: Option<crate::script_edit::Try>,
    pub(crate) tried: Option<crate::script_edit::Outcome>,
    /// Other modules as a link reads them: each one's entry area and that
    /// area's GIT as the install has it, read once.
    pub(crate) module_facts: BTreeMap<String, Result<(String, fmt_odyssey::gff::Gff), String>>,
    /// A bake running (`bake`), and the label of one asked for, which
    /// starts when the scene is next drawn (it bakes from the scene's
    /// lights).
    pub(crate) bake_job: Option<crate::bake::BakeJob>,
    pub(crate) bake_request: Option<String>,
    /// Whether the shown scene was drawn from the project as it is. A moved
    /// or turned thing shown by moving its entity (`follow`) leaves the
    /// scene's own record of it behind, and a bake then draws the area again.
    drawn_exact: bool,
    /// What the bake asked for or running was made from (`light_digest`),
    /// written into its folder when it is done.
    bake_from: Option<String>,
    /// Whether the bake asked for or running is kept in the project when
    /// it is done (`bake renew`).
    bake_renew: bool,
    /// How the lights were drawn: the view's mode, its bake, and whether
    /// the lights are shown. The selected light's reach is drawn over the
    /// view (`ui::reach_in_view`), so a selection never draws the scene
    /// again.
    shown_lights: (kjk_game::light_mode::Mode, Option<PathBuf>, bool),
    /// Whether the navigation mesh is drawn, and what was found of it when
    /// it last was.
    pub(crate) show_nav: bool,
    shown_nav: bool,
    /// The clay view (`clay on`): every creature is drawn in flat grey
    /// (`scene_build::clay`), so shapes are compared without their
    /// textures.
    pub(crate) clay: bool,
    /// The clip every creature loops (`pose <clip>`), in place of the one
    /// its state picks (`scene_build::pose`); none for its own.
    pub(crate) pose: Option<String>,
    /// The animation time the agent link asked for (`anim`), not yet
    /// handed to `console::AnimationTime` (`forward_anim`): a time to hold,
    /// or none to let the clock run.
    pub(crate) anim_asked: Option<Option<f32>>,
    /// The rooms' echo: whether each room's floor shows its kind of room, and
    /// each room of the drawn scene with its kind
    /// (`kjk_game::sound::room::KINDS`).
    pub(crate) show_echo: bool,
    shown_echo: bool,
    pub(crate) room_echoes: Vec<(String, u8)>,
    /// How loud the selected sound object is on every part of the floor is
    /// shown, and for which sound and doors it was last drawn
    /// (`crate::hearing::carries`).
    pub(crate) show_carry: bool,
    shown_carry: Option<(usize, bool)>,
    /// What the last drawing was to show, when it failed (`redraw`). It is
    /// not tried again until one of these changes.
    draw_failed: Option<DrawWanted>,
    /// The drawn area's remaster data (`kjk_game::area_data`), which the
    /// agent link's `reload` reads again.
    pub(crate) area_data: Option<std::sync::Arc<kjk_game::area_data::AreaData>>,
    /// A `reload` found a change that only drawing the area again shows.
    pub(crate) reload_asked: bool,
    /// A `reload` found the flora alone changed: its plants are placed
    /// again without drawing the area again (`apply_flora`).
    pub(crate) flora_asked: bool,
    /// Whether the drawn area's remaster files are watched, and a change is
    /// applied without a `reload` (`watch_area`, the agent link's `watch`).
    pub(crate) watch: bool,
    /// How many changes the watcher applied.
    pub(crate) watched: u32,
    /// A change of the area's files that the redo paths apply in the drawn
    /// scene (`apply_area_change`).
    pub(crate) area_change: Option<kjk_game::area_data::Changed>,
    /// Redos asked by the agent link and not handed to the game's
    /// `kjk_game::redo::Redos` yet (`forward_redos`).
    pub(crate) redos_asked: Vec<kjk_game::redo::RedoKind>,
    /// The game's redos as `live.json` shows them, and their counts asked,
    /// as of the last frame (`forward_redos`).
    pub(crate) redos: (
        serde_json::Value,
        std::collections::BTreeMap<kjk_game::redo::RedoKind, u32>,
    ),
    /// How the flora is drawn (`flora view`).
    pub(crate) flora_view: kjk_game::grass_load::FloraView,
    /// How the floors the area's ground takes over are drawn (`ground view`).
    pub(crate) ground_view: kjk_game::ground::GroundView,
    /// Live debug view of the hanging plants' surface measure field (`hanging view`).
    pub(crate) hanging_view: kjk_game::hanging::HangingView,
    pub(crate) nav_facts: Option<NavFacts>,
    /// A gizmo is being dragged: the scene is not drawn again until it is
    /// let go.
    pub(crate) dragging: bool,
    /// A click `edit pick` asks for, at a point of the view (pixels).
    pub(crate) pending_pick: Option<Vec2>,
    /// A panel waiting to be matched to the level's surface nearest to it
    /// (`match_surface`), which the drawn scene is asked for.
    pub(crate) pending_match: Option<PanelMatch>,
    /// The game's models that the picker offers as KOTOR props
    /// (`kotor_models`), once they are listed.
    pub(crate) kotor_models: Option<std::sync::Arc<Vec<String>>>,
    /// Whether that pick joins the selection (Ctrl held), or leaves it.
    pub(crate) pending_pick_adds: bool,
    /// Objects copied (`edit copy`), for the window's clipboard.
    pub(crate) copied: Option<String>,
    /// The commands the window's buttons and fields asked for in this
    /// frame, run in order after the panels are laid out.
    ///
    /// It held one command. A second one asked for in the same frame took
    /// the place of the first, which was dropped: a field left by a click
    /// on Save took the save's place. A press and its release fall into
    /// one frame when the frame is slow, as it is while the level is drawn
    /// again.
    pub(crate) pending_commands: Vec<String>,
    /// `edit ui ...` commands for the window's own state.
    pub(crate) pending_ui: Vec<Vec<String>>,
    pub(crate) messages: Vec<String>,
    pub(crate) audit: Vec<String>,
    /// A recovery copy an editor that did not close left of this project
    /// (`recover`), until it is taken or discarded.
    pub(crate) recovery: Option<PathBuf>,
    /// Whether the command being run came from an AI (`run`), not from the
    /// window or the command line. Such a command
    /// reads and writes files only in kjk's folder and the project's
    /// (`link_path`), and does not publish.
    pub(crate) from_link: bool,
    /// When this editor's own recovery copy was last written.
    pub(crate) autosave: crate::recover::Autosave,
    /// What the panels ask for in every frame and nothing changes while
    /// the editor is open, each read once: the game's tables by name
    /// (`table`), the area's settings as the install has them
    /// (`install_are`), kjk's light data for the game (`shipped_kind`), and
    /// what the recovery copy is (`recovery_said`).
    ///
    /// Each was read from its file and parsed again in every frame its
    /// panel was open.
    tables: std::sync::Mutex<BTreeMap<String, Option<Table>>>,
    install_are: std::sync::OnceLock<Option<fmt_odyssey::gff::Gff>>,
    recovery_said: std::sync::OnceLock<String>,
    /// Origin of the command currently executing through `bus`.
    pub(crate) active_source: studio_core::bus::CommandSource,
    /// When the editor opened. The time of an edit in a run (`apply_run`)
    /// is counted from it.
    opened: std::time::Instant,
    /// The kinds of object whose markers and labels the view hides.
    pub(crate) hidden: Vec<Kind>,
    /// Why the last edit was refused and when, for the view to show over
    /// the level for a few seconds.
    pub(crate) refusal: Option<(std::time::Instant, String)>,
    /// An installed level's built-in lights and lamps from `data/lights/fittings.toml`
    /// shown read-only in Studio (decision D23).
    pub(crate) shipped_lights: (Vec<studio_core::Light>, Vec<studio_core::Lamp>),
    /// The pictures an AI or `--shot` asked for since the last
    /// frame (`picture::hand_over`).
    pub(crate) pictures_asked: Vec<crate::picture::Asked>,
    /// Where the panels stand with pictures of the view alone
    /// (`picture::panels_hidden`).
    pub(crate) panels: crate::picture::Panels,
    /// The ticket of the picture of `--shot`, once it is asked.
    pub(crate) quit_after_picture: Option<u64>,
    /// What became of the latest pictures, for `live.json`, and how many
    /// had finished when they were copied.
    pub(crate) pictures: Vec<console::Outcome>,
    pub(crate) pictures_finished: u64,
    /// What the command running now answers beyond "ok", for the agent
    /// link: the number of a node it made, or what it found.
    pub(crate) answer: Option<String>,
    /// Why the last edit was refused (`refuse`), until the command that
    /// asked for it takes it.
    refused: Option<String>,
    /// What the editor plays for its user to hear (`listen`).
    pub(crate) listening: crate::listen::Listening,
    /// The listener put into the level, and what they hear.
    pub(crate) hearing: crate::hearing::Hearing,
    /// The install's templates read so far (`template_gff`), by name and
    /// type; `None` for one that does not read. The install does not change
    /// while the editor is open, so each is read and parsed once.
    pub(crate) install_templates:
        std::sync::Mutex<BTreeMap<(String, ResType), Option<fmt_odyssey::gff::Gff>>>,
    /// The quests of the game and of the mods below this one, without the
    /// project's own (`scripts::game_journal`).
    game_journal: fmt_odyssey::gff::Gff,
    /// What the game's other levels have that this one does not, looked
    /// for when it is first asked for.
    elsewhere: std::sync::OnceLock<crate::elsewhere::Elsewhere>,
    /// The links between the level's objects that their scripts make
    /// (`links::table`), found again after a change.
    pub(crate) links: std::sync::Mutex<crate::links::Kept>,
    /// The game's items, creatures and conversations by name, for the
    /// search-and-pick fields (`choose`), read when first asked for.
    pub(crate) names: crate::choose::Names,
    /// The editor's keys (`keys`), read from their file as the editor
    /// opens.
    pub(crate) keys: crate::keys::Keys,
    /// An audit running (`edit audit`): when it started, and where its
    /// output arrives.
    pub(crate) audit_job: Option<(std::time::Instant, AuditResult)>,
    pub(crate) distance: crate::distance::Distance,
    pub(crate) redraws: u32,
    /// The frames since the drawn scene was let go of for a drawing that
    /// is about to be made (`scene_build::redraw`), or `None`.
    pub(crate) released: Option<u8>,
    /// A conversation changed since the creatures' markers were read
    /// (`creature_talks`), with the scene kept as it is drawn.
    talks_stale: bool,
    /// How long the editor's work takes, for `live.json` and the big
    /// level benchmark.
    pub(crate) timings: Timings,
    /// How often the whole project was saved since the editor opened it.
    pub(crate) saves: u64,
    /// The kept bake's facts as last found (`bake_facts`): when, for which
    /// count of changes, its folder, and whether it is stale.
    bake_seen: std::sync::Mutex<Option<BakeSeen>>,
    /// Monotonically incremented every time live asset hot-reload completes.
    pub(crate) reload_generation: u64,
    /// Elapsed wall-clock time (ms) of the most recent asset hot-reload.
    pub(crate) last_reload_ms: f64,
    /// Tier used by the most recent hot-reload (`tier0_toml`, `tier1_texture`,
    /// `tier2_character`, `tier3_full_stage`, or `level_redraw`).
    pub(crate) last_reload_tier: String,
    /// Error message from the most recent failed hot-reload (previous scene is
    /// retained intact until fixed).
    pub(crate) reload_error: Option<String>,
    /// Set by `reload` agent command or `F5` key to trigger an immediate reload.
    pub(crate) manual_reload_requested: bool,
    /// Forces a level-mode `redraw` on the next settle tick after mod remount.
    pub(crate) force_redraw: bool,
    /// Character Preview Mode commands queued by the GUI panel or an AI,
    /// drained in `Update` before `tick_hot_reload` and `picture::hand_over`.
    pub(crate) pending_char_commands: Vec<Vec<String>>,
    /// True when running in Character Preview Mode (`kjk-studio character`) so
    /// level-editor `redraw` does not clobber the character stage.
    pub(crate) character_mode: bool,
}

/// What `bake_facts` keeps: when it looked, the editor's count of changes
/// then, the kept bake's folder, and whether the bake is stale.
type BakeSeen = (std::time::Instant, u64, Option<PathBuf>, bool);

/// The next number for [`EditorState::session`]. The first one is 1.
fn new_session() -> u64 {
    static SESSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl EditorState {
    /// Builds an `EditorState` for Character Preview Mode (`kjk-studio character`)
    /// without opening or creating a level project folder on disk.
    pub(crate) fn new_character(
        setup: EditSetup,
        viewer: bool,
        light_view: kjk_game::light_mode::Mode,
    ) -> EditorState {
        let project = setup.project.clone();
        let game_journal = game_journal(&setup);
        let editor = Editor::new(project);
        let built = editor.changes();
        EditorState {
            session: new_session(),
            ended: BTreeMap::new(),
            setup,
            editor,
            bus: studio_core::bus::CommandBus::default(),
            drawn: Drawn::default(),
            built,
            followed: u64::MAX,
            quiet: SETTLE_FRAMES,
            resting: false,
            memory_mb: (0, 0),
            prop_models: BTreeMap::new(),
            lamp_library: Default::default(),
            creature_talks: BTreeMap::new(),
            made_rooms: BTreeMap::new(),
            collision: None,
            walls_failed: None,
            standing: None,
            show_collision: false,
            shown_collision: false,
            viewer,
            shown_viewer: viewer,
            viewer_since: viewer.then(std::time::Instant::now),
            show_nav: false,
            shown_nav: false,
            clay: false,
            pose: None,
            anim_asked: None,
            show_echo: false,
            shown_echo: false,
            room_echoes: Vec::new(),
            show_carry: false,
            shown_carry: None,
            draw_failed: None,
            area_data: None,
            reload_asked: false,
            flora_asked: false,
            watch: false,
            watched: 0,
            area_change: None,
            redos_asked: Vec::new(),
            redos: (serde_json::Value::Null, std::collections::BTreeMap::new()),
            flora_view: kjk_game::grass_load::FloraView::Plants,
            ground_view: kjk_game::ground::GroundView::Off,
            hanging_view: kjk_game::hanging::HangingView::Off,
            light_view,
            bake: None,
            show_lights: false,
            play_lighting: crate::play_lighting::load(),
            kind_originals: BTreeMap::new(),
            bake_entry: studio_core::levels::BakeEntry::default(),
            levels_original: BTreeMap::new(),
            room_measures: None,
            show_levels: false,
            show_sky: false,
            show_far_haze: false,
            far_haze: None,
            show_heat: false,
            show_eyes: false,
            look_draft: None,
            sky_draft: None,
            sky_lanes: Default::default(),
            suns_now: Default::default(),
            script_errors: BTreeMap::new(),
            bake_misfit: None,
            script_round: 0,
            look: crate::problems::Look::default(),
            drafts: BTreeMap::new(),
            project_scripts: std::collections::BTreeSet::new(),
            brought: std::collections::BTreeSet::new(),
            script_try: None,
            tried: None,
            module_facts: BTreeMap::new(),
            bake_job: None,
            bake_request: None,
            drawn_exact: false,
            bake_from: None,
            bake_renew: false,
            shown_lights: (light_view, None, false),
            nav_facts: None,
            dragging: false,
            pending_pick: None,
            pending_match: None,
            kotor_models: None,
            pending_pick_adds: false,
            copied: None,
            pending_commands: Vec::new(),
            pending_ui: Vec::new(),
            messages: Vec::new(),
            audit: Vec::new(),
            recovery: None,
            from_link: false,
            autosave: Default::default(),
            tables: Default::default(),
            install_are: Default::default(),
            recovery_said: Default::default(),
            active_source: studio_core::bus::CommandSource::Window,
            opened: std::time::Instant::now(),
            hidden: Vec::new(),
            refusal: None,
            shipped_lights: (Vec::new(), Vec::new()),
            pictures_asked: Vec::new(),
            panels: Default::default(),
            quit_after_picture: None,
            pictures: Vec::new(),
            pictures_finished: 0,
            answer: None,
            refused: None,
            listening: Default::default(),
            hearing: Default::default(),
            install_templates: Default::default(),
            game_journal,
            elsewhere: Default::default(),
            links: Default::default(),
            names: Default::default(),
            keys: crate::keys::Keys::standard(),
            audit_job: None,
            distance: crate::distance::Distance::default(),
            redraws: 0,
            released: None,
            talks_stale: false,
            timings: Timings::default(),
            saves: 0,
            bake_seen: Default::default(),
            reload_generation: 0,
            last_reload_ms: 0.0,
            last_reload_tier: "initial".into(),
            reload_error: None,
            manual_reload_requested: false,
            force_redraw: false,
            pending_char_commands: Vec::new(),
            character_mode: true,
        }
    }

    /// The state `setup` starts from, with its scene drawn.
    pub fn new(setup: EditSetup) -> Result<(EditorState, LoadedScene), String> {
        Self::new_viewing(setup, false)
    }

    /// The editor of `setup`, drawn once, in viewer mode when `viewer` is
    /// set (`kjk-studio --viewer`), so that turning viewer mode on does not
    /// draw the whole area a second time.
    pub fn new_viewing(
        setup: EditSetup,
        viewer: bool,
    ) -> Result<(EditorState, LoadedScene), String> {
        let mut project = setup.project.clone();
        let game_journal = game_journal(&setup);
        // Built-in lights and lamps from `data/lights/fittings.toml` are kept
        // strictly read-only in `shipped_lights` (decision D23): adding a mod
        // light saves only that mod light into `areas/<module>.toml`.
        let mut shipped_lights = (Vec::new(), Vec::new());
        if project.map.is_none() && !setup.proving_ground {
            let text = match &setup.light_data {
                Some(folder) => {
                    let path = folder.join("fittings.toml");
                    std::fs::read_to_string(&path).unwrap_or_else(|_| SHIPPED_FITTINGS.to_string())
                }
                None => SHIPPED_FITTINGS.to_string(),
            };
            shipped_lights = (
                studio_core::area::read_shipped_lights(&text, &project.game, &project.module)
                    .unwrap_or_else(|_| Vec::new()),
                studio_core::area::read_shipped_lamps(&text, &project.game, &project.module)
                    .unwrap_or_else(|_| Vec::new()),
            );
        }
        // The module's bake, and the levels its rooms aim at.
        let (bake_entry, levels_original) = match &setup.light_data {
            Some(folder) => {
                let entry = std::fs::read_to_string(folder.join("bake.toml"))
                    .map(|text| studio_core::levels::bake_entry(&text, &project.module))
                    .unwrap_or_else(|_| studio_core::levels::BakeEntry::default());
                let levels = (entry.levels.as_ref())
                    .filter(|file| studio_core::levels::plain_file(file))
                    .and_then(|file| std::fs::read_to_string(folder.join(file)).ok())
                    .map(|text| studio_core::levels::read_levels(&text))
                    .unwrap_or_else(BTreeMap::new);
                (entry, levels)
            }
            None => (studio_core::levels::BakeEntry::default(), BTreeMap::new()),
        };
        let mut setup = setup;
        if let Some(kept) = kept_bake_dir(&project.folder, &project.module) {
            setup.bakes.retain(|had| *had != kept);
            setup.bakes.insert(0, kept);
        }
        if project.levels.is_empty() && !levels_original.is_empty() {
            project.levels = levels_original.clone();
        }
        let project_scripts = crate::script_edit::project_scripts(&project);
        let recovery = crate::recover::found(&project.id);
        let editor = Editor::new(project);
        let mut state = EditorState {
            session: new_session(),
            ended: BTreeMap::new(),
            setup,
            editor,
            bus: studio_core::bus::CommandBus::default(),
            drawn: Drawn::default(),
            built: u64::MAX,
            followed: u64::MAX,
            quiet: SETTLE_FRAMES,
            resting: false,
            memory_mb: (0, 0),
            prop_models: BTreeMap::new(),
            lamp_library: Default::default(),
            creature_talks: BTreeMap::new(),
            made_rooms: BTreeMap::new(),
            collision: None,
            walls_failed: None,
            standing: None,
            show_collision: false,
            shown_collision: false,
            viewer,
            shown_viewer: viewer,
            viewer_since: viewer.then(std::time::Instant::now),
            show_nav: false,
            shown_nav: false,
            clay: false,
            pose: None,
            anim_asked: None,
            show_echo: false,
            shown_echo: false,
            room_echoes: Vec::new(),
            show_carry: false,
            shown_carry: None,
            draw_failed: None,
            area_data: None,
            reload_asked: false,
            flora_asked: false,
            watch: true,
            watched: 0,
            area_change: None,
            redos_asked: Vec::new(),
            redos: (serde_json::Value::Null, std::collections::BTreeMap::new()),
            flora_view: kjk_game::grass_load::FloraView::Plants,
            ground_view: kjk_game::ground::GroundView::Off,
            hanging_view: kjk_game::hanging::HangingView::Off,
            light_view: kjk_game::light_mode::Mode::Off,
            bake: None,
            show_lights: false,
            play_lighting: crate::play_lighting::load(),
            kind_originals: BTreeMap::new(),
            bake_entry,
            levels_original,
            room_measures: None,
            show_levels: false,
            show_sky: false,
            show_far_haze: false,
            far_haze: None,
            show_heat: false,
            show_eyes: false,
            look_draft: None,
            sky_draft: None,
            sky_lanes: Default::default(),
            suns_now: Default::default(),
            script_errors: BTreeMap::new(),
            bake_misfit: None,
            script_round: 0,
            look: crate::problems::Look::default(),
            drafts: BTreeMap::new(),
            project_scripts,
            brought: std::collections::BTreeSet::new(),
            script_try: None,
            tried: None,
            module_facts: BTreeMap::new(),
            bake_job: None,
            bake_request: None,
            drawn_exact: false,
            bake_from: None,
            bake_renew: false,
            shown_lights: (kjk_game::light_mode::Mode::Off, None, false),
            nav_facts: None,
            dragging: false,
            pending_pick: None,
            pending_match: None,
            kotor_models: None,
            pending_pick_adds: false,
            copied: None,
            pending_commands: Vec::new(),
            pending_ui: Vec::new(),
            messages: Vec::new(),
            audit: Vec::new(),
            recovery,
            from_link: false,
            autosave: Default::default(),
            tables: Default::default(),
            install_are: Default::default(),
            recovery_said: Default::default(),
            active_source: studio_core::bus::CommandSource::Window,
            opened: std::time::Instant::now(),
            hidden: Vec::new(),
            refusal: None,
            shipped_lights,
            pictures_asked: Vec::new(),
            panels: Default::default(),
            quit_after_picture: None,
            pictures: Vec::new(),
            pictures_finished: 0,
            answer: None,
            refused: None,
            listening: Default::default(),
            hearing: Default::default(),
            install_templates: Default::default(),
            game_journal,
            elsewhere: Default::default(),
            links: Default::default(),
            names: Default::default(),
            keys: crate::keys::Keys::standard(),
            audit_job: None,
            distance: crate::distance::Distance::default(),
            redraws: 0,
            released: None,
            talks_stale: false,
            timings: Timings::default(),
            saves: 0,
            bake_seen: Default::default(),
            reload_generation: 0,
            last_reload_ms: 0.0,
            last_reload_tier: "initial".into(),
            reload_error: None,
            manual_reload_requested: false,
            force_redraw: false,
            pending_char_commands: Vec::new(),
            character_mode: false,
        };
        let game = state.editor.project.game.clone();
        for kind in state.editor.project.kinds.clone() {
            studio_core::recover::keep_kind_original(
                &mut state.kind_originals,
                &kind.texture,
                kind.on,
                |tex, on| shipped_kind_for(&game, tex, on),
            );
        }
        let mut scene = draw(&mut state)?;
        state.area_data = Some(std::sync::Arc::clone(&scene.area_data));
        state.first_screen(&mut scene);
        for note in state.editor.project.notes.clone() {
            state.say(note);
        }
        if !state.setup.program.is_file() {
            state.say(format!(
                "kjk executable not found at {} (required for Play, Walk, and script/conversation \
                 tests).",
                state.setup.program.display()
            ));
        }
        if let Some(folder) = &state.recovery {
            let what = state.recovery_said(folder).to_string();
            state.say(format!(
                "Autosave found ({what}). Choose Recover or Discard."
            ));
        }
        let mut key_problems = Vec::new();
        state.keys = crate::keys::Keys::load(&mut |problem| key_problems.push(problem));
        for problem in key_problems {
            state.say(problem);
        }
        Ok((state, scene))
    }

    /// Puts what the mod has on the screen as Studio opens it. The camera
    /// starts at the first thing that the mod adds to the level. A mod without
    /// a level of its own opens the window of its conversation, or of its items
    /// and quests.
    fn first_screen(&mut self, scene: &mut LoadedScene) {
        if let Some(entry) = self.first_place(scene) {
            scene.entry = Some(entry);
        }
        let shown = &self.setup.shown;
        if self.viewer || !(shown.levels.is_empty() && shown.areas.is_empty()) {
            return;
        }
        let first =
            |kinds: &[ResType]| (shown.things.iter()).find(|thing| kinds.contains(&thing.kind));
        if let Some(talk) = first(&[ResType::DLG]) {
            self.pending_ui
                .push(vec!["conversation".into(), talk.name.clone()]);
        }
        if first(&[ResType::UTI, ResType::JRL]).is_some() {
            self.pending_ui.push(vec!["adventure".into()]);
        }
    }

    /// Where the camera stands, and which way it faces, to see the first thing
    /// that the mod adds to the level.
    fn first_place(&self, scene: &LoadedScene) -> Option<([f32; 3], [f32; 2])> {
        let project = &self.editor.project;
        if project.map.is_some() {
            return None;
        }
        let level = &project.area_file;
        let added = (level.props.iter().map(|prop| prop.position))
            .chain(level.panels.iter().map(|panel| panel.position))
            .chain(level.lamps.iter().map(|lamp| lamp.at))
            .chain(level.lights.iter().map(|light| light.at))
            .chain(level.effects.iter().map(|effect| effect.at))
            .next();
        let at = Vec3::from_array(added.or_else(|| self.first_of_records())?);
        let (entry, _) = scene.entry?;
        let away = (Vec3::from_array(entry) - at).truncate();
        let away = if away.length() < 0.1 {
            Vec2::X
        } else {
            away.normalize()
        };
        let eye = at + (away * FIRST_VIEW_M).extend(0.0);
        Some((eye.to_array(), (-away).to_array()))
    }

    /// Where the first object stands that a record of the mod adds to the
    /// level.
    fn first_of_records(&self) -> Option<[f32; 3]> {
        self.setup.shown.changed.as_ref()?;
        let bytes = (self.setup.resolver).read(&self.editor.project.area, ResType::GIT)?;
        let whole = fmt_odyssey::gff::Gff::parse(&bytes).ok()?;
        let own = self.editor.entries();
        let count = |kind| own.iter().filter(|entry| entry.kind == kind).count();
        (studio_core::git::entries(&whole).into_iter())
            .find(|entry| entry.index >= count(entry.kind))
            .map(|entry| entry.position)
    }

    /// Synchronizes UI draft widgets from `editor.drafts` after undo/redo,
    /// command-bus draft edits, or recovery, reconciling both updates and
    /// removals (finding 48).
    pub(crate) fn sync_drafts_from_editor(&mut self) {
        self.drafts
            .retain(|name, draft| self.editor.drafts.contains_key(name) || !draft.changed());
        for (name, source) in &self.editor.drafts {
            let saved = self.editor.project.script(name);
            let saved = saved.map_or_else(String::new, crate::script_edit::text_of);
            self.drafts.insert(
                name.clone(),
                crate::script_edit::Draft {
                    text: source.clone(),
                    saved,
                },
            );
        }
        self.sync_brought_scripts();
    }

    /// What was read of the scripts counts as old when an edit, an undo or a
    /// recovery changed which scripts came along from other levels.
    pub(crate) fn sync_brought_scripts(&mut self) {
        let project = &self.editor.project;
        if !self.brought.iter().eq(project.brought.keys()) {
            // A script that goes with the next save comes along again with the
            // next object that needs it.
            for name in self.brought.iter().filter(|name| project.script_goes(name)) {
                self.project_scripts.remove(name);
            }
            self.brought = project.brought.keys().cloned().collect();
            self.script_round = self.script_round.wrapping_add(1);
        }
    }

    /// The names of the project's scripts: those in its folder and those that
    /// came along with an object from another level.
    pub(crate) fn own_scripts(&self) -> std::collections::BTreeSet<String> {
        let brought = self.editor.project.brought.keys();
        (self.project_scripts.iter().chain(brought).cloned()).collect()
    }

    pub(crate) fn has_own_script(&self, name: &str) -> bool {
        self.project_scripts.contains(name) || self.editor.project.brought.contains_key(name)
    }
}

impl EditorState {
    /// How many times the area has been drawn since Studio started.
    pub(crate) fn drawings(&self) -> u32 {
        self.redraws
    }

    /// Whether the editor has work of its own in hand: an edit not yet
    /// drawn, a drawing or a bake asked for, commands waiting, a picture or
    /// a redo asked and not handed on, a change of the area's files, or a
    /// script or an audit running. A headless Studio does not rest then
    /// (`rest`).
    pub(crate) fn has_work(&self) -> bool {
        self.quiet < SETTLE_FRAMES
            || self.reload_asked
            || self.flora_asked
            || self.area_change.is_some()
            || self.bake_request.is_some()
            || self.script_try.is_some()
            || self.audit_job.is_some()
            || self.distance.running().is_some()
            || !self.pending_commands.is_empty()
            || !self.pending_ui.is_empty()
            || !self.pictures_asked.is_empty()
            || !self.redos_asked.is_empty()
            || self.dragging
    }
}

impl EditorState {
    /// Whether anything is not saved: the project's edits, a file that the
    /// last save left alone, a script written in the viewer, or a change of the
    /// sky, the far haze or the look.
    pub(crate) fn unsaved(&self) -> bool {
        self.editor.unsaved()
            || self.drafts.values().any(crate::script_edit::Draft::changed)
            || self
                .sky_draft
                .as_ref()
                .is_some_and(crate::sky::SkyDraft::unsaved)
            || self
                .far_haze
                .as_ref()
                .is_some_and(crate::far_haze::Draft::unsaved)
            || (self.look_draft.as_ref()).is_some_and(crate::look_tables::Draft::unsaved)
    }

    /// The game's table `name` (`NAME.2da`), read the first time it is
    /// asked for; `None` when the game has none that reads.
    pub(crate) fn table(&self, name: &str) -> Option<Table> {
        let mut tables = (self.tables.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        tables
            .entry(name.to_ascii_lowercase())
            .or_insert_with(|| self.setup.resolver.two_da(name).map(std::sync::Arc::new))
            .clone()
    }

    /// What the recovery copy in `folder` is (`recover::describe`), as it
    /// was when it was first asked for.
    pub(crate) fn recovery_said(&self, folder: &std::path::Path) -> &str {
        (self.recovery_said).get_or_init(|| crate::recover::describe(folder))
    }

    /// Writes every script changed in the viewer to the project's `override/`
    /// folder. Returns why each file that it left alone was left alone.
    pub(crate) fn write_drafts(&mut self) -> Result<Vec<String>, String> {
        let scripts = self.scripts_to_write();
        let left = match scripts.is_empty() {
            true => Vec::new(),
            false => self.editor.save_scripts(&scripts)?,
        };
        self.scripts_written();
        Ok(left)
    }

    /// The scripts that a save writes, each by its name and its bytes. An
    /// unchanged script is there so that the save can say that its file is
    /// gone.
    fn scripts_to_write(&self) -> BTreeMap<String, Vec<u8>> {
        let project = &self.editor.project;
        (self.drafts.iter())
            .filter(|(name, draft)| draft.changed() || project.script(name).is_some())
            .map(|(name, draft)| (name.clone(), crate::script_edit::bytes_of(&draft.text).0))
            .collect()
    }

    /// Notes which scripts the save wrote, and says what the player should know
    /// about the save.
    ///
    /// The draft's text becomes the text as written, with a `?` for each
    /// character that a script file cannot have.
    fn scripts_written(&mut self) {
        let project = &self.editor.project;
        let mut written = 0;
        let mut lost = Vec::new();
        for (name, draft) in self.drafts.iter_mut().filter(|(_, draft)| draft.changed()) {
            let (bytes, replaced) = crate::script_edit::bytes_of(&draft.text);
            if project.script(name).as_ref() != Some(&bytes) {
                continue;
            }
            draft.text = crate::script_edit::text_of(bytes);
            draft.saved = draft.text.clone();
            if replaced > 0 {
                lost.push(format!("{replaced} in {name}"));
            }
            written += 1;
        }
        // The save also wrote the scripts that came along from other levels.
        self.project_scripts = crate::script_edit::project_scripts(project);
        for note in project.known.take_notes() {
            self.say(note);
        }
        if !lost.is_empty() {
            self.say(format!(
                "Unsupported characters replaced with '?' (Windows-1252): {}",
                lost.join(", ")
            ));
        }
        if written > 0 {
            let scripts = if written == 1 { "script" } else { "scripts" };
            self.say(format!("Saved {written} {scripts}."));
        }
    }

    /// The script `name` held as a draft: the project's own, read from its
    /// `override/` folder, else a copy of the install's source, else a new one.
    pub(crate) fn draft_of(&mut self, name: &str) -> Result<(), String> {
        if self.drafts.contains_key(name) {
            return Ok(());
        }
        if let Some(problem) = crate::script_edit::name_problem(name) {
            return Err(problem);
        }
        let text_of = crate::script_edit::text_of;
        let own = self.editor.project.read_script(name).map(text_of);
        let draft = match own {
            Some(text) => crate::script_edit::Draft {
                saved: text.clone(),
                text,
            },
            None => {
                // The install's source, else its compiled script read back
                // into source, else a new script.
                let decompiled = || {
                    let bytes = self.setup.resolver.read(name, ResType::NCS)?;
                    let ncs = fmt_odyssey::ncs::Ncs::parse(&bytes).ok()?;
                    let catalog = self.setup.catalog.as_ref()?;
                    crate::script_view::decompiled(name, &ncs, catalog).ok()
                };
                let text = self
                    .setup
                    .resolver
                    .read(name, ResType::NSS)
                    .map(text_of)
                    .or_else(decompiled)
                    .unwrap_or_else(|| crate::script_edit::template(name, false));
                // Not in the folder yet: it is written at the next save.
                crate::script_edit::Draft {
                    text,
                    saved: String::new(),
                }
            }
        };
        self.drafts.insert(name.to_string(), draft);
        Ok(())
    }

    pub(crate) fn say(&mut self, message: impl Into<String>) {
        let message = message.into();
        info!(target: "editor", "{message}");
        self.messages.push(message);
        let over = self.messages.len().saturating_sub(8);
        self.messages.drain(..over);
    }

    /// Says how long work ended, and keeps it for an AI that waits for it.
    pub(crate) fn end(&mut self, job: crate::run::Job, how: Result<String, String>) {
        let (Ok(message) | Err(message)) = &how;
        self.say(message);
        self.ended.insert(job, how);
    }

    /// Says why an edit was refused, and keeps it for the command that
    /// asked for the edit (`command`), which answers with it.
    fn refuse(&mut self, why: String) {
        self.refused = Some(why.clone());
        self.refusal = Some((std::time::Instant::now(), why.clone()));
        self.say(why);
    }

    pub(crate) fn apply(&mut self, edit: Edit) {
        let (before, follows) = (self.editor.changes(), self.follows(&edit));
        self.talks_stale |= changes_talk(&edit);
        let source = if self.from_link {
            studio_core::bus::CommandSource::AgentLink
        } else {
            self.active_source
        };
        if let Err(why) = self.bus.dispatch(
            &mut self.editor,
            source,
            studio_core::bus::Command::Edit(edit),
        ) {
            self.refuse(why);
        }
        self.followed_to(before, follows);
        self.quiet = 0;
    }

    /// `edits` made as one, one undo step (`CommandBus::dispatch(EditMany)`):
    /// what is done to everything selected.
    pub(crate) fn apply_many(&mut self, edits: Vec<Edit>) {
        let (before, follows) = (
            self.editor.changes(),
            !edits.is_empty() && edits.iter().all(|edit| self.follows(edit)),
        );
        self.talks_stale |= edits.iter().any(changes_talk);
        let source = if self.from_link {
            studio_core::bus::CommandSource::AgentLink
        } else {
            self.active_source
        };
        if let Err(why) = self.bus.dispatch(
            &mut self.editor,
            source,
            studio_core::bus::Command::EditMany(edits),
        ) {
            self.refuse(why);
        }
        self.followed_to(before, follows);
        self.quiet = 0;
    }

    /// `apply_many`, joining the last edit's undo step (a drag).
    pub(crate) fn apply_many_continuing(&mut self, edits: Vec<Edit>) {
        let (before, follows) = (
            self.editor.changes(),
            !edits.is_empty() && edits.iter().all(|edit| self.follows(edit)),
        );
        self.talks_stale |= edits.iter().any(changes_talk);
        if let Err(why) = self.editor.apply_many_continuing(edits) {
            self.refuse(why);
        }
        self.followed_to(before, follows);
        self.quiet = 0;
    }

    /// `apply`, joining the last edit's undo step (a drag).
    pub(crate) fn apply_continuing(&mut self, edit: Edit) {
        let (before, follows) = (self.editor.changes(), self.follows(&edit));
        self.talks_stale |= changes_talk(&edit);
        if let Err(why) = self.editor.apply_continuing(edit) {
            self.refuse(why);
        }
        self.followed_to(before, follows);
        self.quiet = 0;
    }

    /// `apply`, as one of a run of edits to the setting `key`
    /// (`Editor::apply_run`): what a slider, a colour picker or a text
    /// field of the window changes once a frame or a letter. The commands
    /// do not make runs: each command is an undo step.
    pub(crate) fn apply_run(&mut self, key: &str, edit: Edit) {
        let (before, follows) = (self.editor.changes(), self.follows(&edit));
        self.talks_stale |= changes_talk(&edit);
        let at = self.opened.elapsed();
        if let Err(why) = self.editor.apply_run(key, at, edit) {
            self.refuse(why);
        }
        self.followed_to(before, follows);
        self.quiet = 0;
    }

    /// Whether `edit` only moves or turns a thing that `follow` puts where
    /// it now is, with nothing else drawn changing with it. A thing whose
    /// fittings light the room (a placeable, a door, a lamp, a light, a
    /// new map's room) counts only while the view shows the game's own
    /// lightmaps. The collision and the navigation mesh, while shown, are
    /// drawn again after any move.
    fn follows(&self, edit: &Edit) -> bool {
        use kjk_game::light_mode::Mode;
        if draws_nothing(edit) {
            return true;
        }
        let target = match edit {
            Edit::Move(target, _) | Edit::Turn(target, _) => *target,
            // A lamp moved or turned in its details, as the gizmo turns it.
            Edit::SetLamp(at, lamp) => {
                let Some(was) = self.editor.project.area_file.lamps.get(*at) else {
                    return false;
                };
                let placed_alone = studio_core::Lamp {
                    at: was.at,
                    yaw: was.yaw,
                    pitch: was.pitch,
                    roll: was.roll,
                    ..lamp.clone()
                } == *was;
                if !placed_alone {
                    return false;
                }
                Target::Lamp(*at)
            }
            _ => return false,
        };
        if self.show_collision || self.show_nav || self.show_echo || self.show_carry {
            return false;
        }
        let unlit = self.light_view == Mode::Off;
        match target {
            Target::Object(
                Kind::Creature
                | Kind::Waypoint
                | Kind::Sound
                | Kind::Store
                | Kind::Encounter
                | Kind::Trigger,
                _,
            )
            | Target::Prop(_)
            | Target::Panel(_)
            | Target::Box(_)
            | Target::Entry => true,
            Target::Object(Kind::Placeable | Kind::Door, _)
            | Target::Room(_)
            | Target::Lamp(_)
            | Target::Light(_) => unlit,
            // Its effect is laid out where it stands when the scene is
            // drawn (`ambient_fx::preview`): the area is drawn again.
            Target::Effect(_) => false,
            // The sun lights everything: the area is drawn again.
            Target::Fitted(_) | Target::Sun => false,
        }
    }

    /// Keeps the scene as it is drawn after an edit that `follows`, when
    /// every change since the drawing was one (`followed`).
    fn followed_to(&mut self, before: u64, follows: bool) {
        let chained = before == self.built || before == self.followed;
        if follows && chained {
            self.followed = self.editor.changes();
        }
    }
}

/// Whether `edit` changes nothing the scene draws: a conversation, or one
/// of the project's items or its journal. A conversation does change a
/// creature's marker, which `redraw` reads again without drawing the area. Typing a conversation's line
/// makes an edit at each key, and the whole area was drawn again after
/// each pause in the typing.
fn draws_nothing(edit: &Edit) -> bool {
    match edit {
        // A template no object of the area is made from.
        Edit::SetTemplate { .. } | Edit::DropTemplate(_) => true,
        Edit::MarkQuestOwned(_) | Edit::UnmarkQuestOwned(_) => true,
        _ => changes_talk(edit),
    }
}

/// Whether `edit` changes a conversation, which a creature's marker reads
/// (`markers::creature_talks`).
fn changes_talk(edit: &Edit) -> bool {
    matches!(
        edit,
        Edit::NewConversation { .. } | Edit::Conversation(..) | Edit::DropConversation(_)
    )
}

impl EditorState {
    /// Turns viewer mode on or off (`viewer`). The scene is drawn again,
    /// without or with the editor's boxes and outlines.
    pub(crate) fn set_viewer(&mut self, on: bool) {
        if on && !self.viewer {
            self.viewer_since = Some(std::time::Instant::now());
        }
        self.viewer = on;
    }

    fn area_index(ir: &ModuleIr, area: &str) -> Option<usize> {
        ir.areas
            .iter()
            .position(|candidate| candidate.resref.eq_ignore_ascii_case(area))
    }

    /// A new map's module as it is now (saved or not): its `module.ifo`,
    /// its area's ARE, layout and visibility, and its rooms' copies, made
    /// from the install's rooms.
    fn map_files(&mut self) -> Vec<(String, ResType, Vec<u8>)> {
        let project = &self.editor.project;
        let Some(map) = &project.map else {
            return Vec::new();
        };
        let (module, area) = (project.module.clone(), project.area.clone());
        let mut files = vec![
            (
                "module".to_string(),
                ResType::IFO,
                map_build::kotor::ifo(map).write(),
            ),
            (
                area.clone(),
                ResType::LYT,
                map_build::kotor::layout(map).write(),
            ),
            (
                area.clone(),
                ResType::VIS,
                map_build::kotor::visibility(map).write(),
            ),
        ];
        if let Some(are) = &project.are {
            files.push((area.clone(), ResType::ARE, are.write()));
        }
        let rooms = map.rooms.clone();
        let mut problems = Vec::new();
        let mut used = std::collections::BTreeSet::new();
        for (index, room) in rooms.iter().enumerate() {
            let name = map_build::kotor::room_name(&module, index);
            let source_model = map_build::kotor::source_model(&room.source);
            let by: [f32; 3] = std::array::from_fn(|axis| room.position[axis] - room.from[axis]);
            let own_light = map_build::kotor::own_light(map, index);
            let key = (
                name.clone(),
                source_model,
                [by[0], by[1], by[2], room.yaw].map(f32::to_bits),
                own_light,
            );
            if !self.made_rooms.contains_key(&key) {
                let resolver = &self.setup.resolver;
                let read = |name: &str, restype: ResType| resolver.read(name, restype);
                match map_build::kotor::room_copy(room, &name, own_light, &read) {
                    Ok(made) => {
                        self.made_rooms.insert(key.clone(), made);
                    }
                    Err(why) => {
                        problems.push(why);
                        continue;
                    }
                }
            }
            files.extend(self.made_rooms[&key].iter().cloned());
            used.insert(key);
        }
        // A copy of a room where it no longer stands is dropped.
        self.made_rooms.retain(|key, _| used.contains(key));
        for problem in problems {
            self.say(problem);
        }
        files
    }

    /// The resolver with the edited GIT, the project's templates and a new
    /// map's module as they are now (saved or not) over the project's
    /// folder.
    fn resolver(&mut self) -> Resolver {
        let held = |bytes: Vec<u8>| Location {
            path: PathBuf::from("editor"),
            offset: 0,
            size: bytes.len() as u64,
            held: Some(bytes.into()),
            kjkm: None,
        };
        let mut resources = BTreeMap::new();
        resources.insert(
            (self.editor.project.area.clone(), ResType::GIT),
            held(self.editor.project.git.write()),
        );
        for (resref, made) in &self.editor.project.templates {
            resources.insert((resref.clone(), made.restype), held(made.gff.write()));
        }
        // An installed area's ARE as the project changes it.
        if self.editor.project.map.is_none()
            && let Some(are) = &self.editor.project.are
        {
            resources.insert(
                (self.editor.project.area.clone(), ResType::ARE),
                held(are.write()),
            );
        }
        for (resref, restype, bytes) in self.map_files() {
            resources.insert((resref, restype), held(bytes));
        }
        self.setup.resolver.with_layer(Layer {
            name: "editor".into(),
            rank: Rank::Directory,
            resources,
            hidden: Default::default(),
        })
    }

    /// What the game's other levels have that this one does not.
    pub(crate) fn elsewhere(&self) -> &crate::elsewhere::Elsewhere {
        self.elsewhere.get_or_init(|| {
            crate::elsewhere::Elsewhere::of(
                self.setup.game,
                &self.setup.modules,
                &self.setup.resolver,
            )
        })
    }

    /// A template as the object would be made from it: the project's own
    /// (saved or not), else the install's.
    ///
    /// The project's own is taken when it is of the kind asked for. The
    /// project keeps its templates by lowercase name, one of a name, of
    /// any kind. Found by the name alone, an item was given to what asked
    /// for a creature's template or for the journal. A name in capitals
    /// found none, and the install's template was shown for an object
    /// whose own the project had changed.
    pub(crate) fn template_gff(
        &self,
        resref: &str,
        restype: ResType,
    ) -> Option<fmt_odyssey::gff::Gff> {
        let own = (self.editor.project.templates).get(&resref.to_ascii_lowercase());
        if let Some(made) = own.filter(|made| made.restype == restype) {
            return Some(made.gff.clone());
        }
        let read = || {
            self.setup
                .resolver
                .read(resref, restype)
                .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
        };
        // The panels ask for the selected object's template every frame.
        let Ok(mut kept) = self.install_templates.lock() else {
            return read();
        };
        kept.entry((resref.to_ascii_lowercase(), restype))
            .or_insert_with(read)
            .clone()
    }

    /// What says what an object does: its template for a kind made from
    /// one (the project's copy, else the install's), its own GIT entry for
    /// a kind read whole from it (a door, a waypoint).
    pub(crate) fn behaviour_source(
        &self,
        kind: Kind,
        entry: &Entry,
    ) -> Option<fmt_odyssey::gff::Gff> {
        self.behaviour_source_in(&self.editor.project.git, kind, entry)
    }

    /// `behaviour_source` for an object of the GIT `git`: the level edited
    /// now, or another level of the project.
    pub(crate) fn behaviour_source_in(
        &self,
        git: &fmt_odyssey::gff::Gff,
        kind: Kind,
        entry: &Entry,
    ) -> Option<fmt_odyssey::gff::Gff> {
        match studio_core::template::restype(kind) {
            Some(restype) => self.template_gff(&entry.template, restype),
            None => {
                studio_core::git::item(git, kind, entry.index).map(|item| fmt_odyssey::gff::Gff {
                    file_type: *b"GIT ",
                    root: item.clone(),
                })
            }
        }
    }

    /// Makes `change` in the template of `target` through `CommandBus`.
    pub(crate) fn change_template(&mut self, target: Target, change: Change) {
        let resolver = &self.setup.resolver;
        let read = |name: &str, restype: ResType| resolver.read(name, restype);
        let series = own_series(&self.editor.project.name);
        let taken = |name: &str| {
            outside_series(name, studio_core::template::PREFIX, series)
                || studio_core::template::TYPES
                    .iter()
                    .any(|(restype, _)| resolver.find(name, *restype).is_some())
        };
        let source = if self.from_link {
            studio_core::bus::CommandSource::AgentLink
        } else {
            self.active_source
        };
        if let Err(why) = self.bus.dispatch_with_install(
            &mut self.editor,
            source,
            studio_core::bus::Command::ChangeTemplate { target, change },
            (&read, &taken),
        ) {
            self.refuse(why);
        }
        self.quiet = 0;
    }

    /// The edited area's collision, with the project's boxes and solid
    /// props/panels, built again when the project changed since.
    pub(crate) fn collision(&mut self) -> Option<&collision_odyssey::ModuleCollision> {
        if self.setup.proving_ground {
            return None;
        }
        let changes = self.editor.changes();
        if self.collision.as_ref().is_none_or(|(at, _)| *at != changes) {
            let resolver = self.resolver();
            let area = self.editor.project.effective_area();
            let mut ja_prop_triangles = Vec::new();
            if let Some(stack) = &self.setup.ja {
                let base = stack.base();
                for prop in area.solid_ja_props() {
                    let model_path = fmt_ja::game_path(&prop.model);
                    if let Some(found) = base.get(model_path.as_str())
                        && let Ok(bytes) = stack.read(&model_path, found.source)
                        && let Ok(md3) = fmt_ja::md3::parse(&bytes)
                    {
                        ja_prop_triangles
                            .extend(kjk_game::level_data::prop_md3_triangles(prop, &md3));
                    }
                }
            }
            let additions = session::area_additions::AreaAdditions {
                area: Some(std::sync::Arc::new(area)),
                ja_prop_triangles,
            };
            let game = self.setup.game.key();
            let module = self.editor.project.module.clone();
            let clip = match collision_odyssey::built_in_clip(game, &module) {
                Ok(clip) => clip,
                Err(why) => {
                    self.say(why);
                    None
                }
            };
            let clip = session::area_additions::apply_clip(clip, Some(&additions));
            match collision_odyssey::build_module(
                &ResolverSource(&resolver),
                &module,
                clip.as_ref(),
                &collision_odyssey::BuildOptions::default(),
            ) {
                Ok(mut built) => {
                    built.set_doors(collision_odyssey::Doors::Openable);
                    self.collision = Some((changes, built));
                }
                Err(why) => {
                    self.say(format!("Collision build failed: {why}"));
                    return None;
                }
            }
        }
        self.collision.as_ref().map(|(_, built)| built)
    }

    /// The navigation mesh as play bakes it, with the project's changes.
    pub(crate) fn floor_mesh(&mut self) -> Option<collision::nav::NavMesh> {
        let boxes = self.editor.project.area_file.boxes.clone();
        // A new map's rooms cut from a Jedi Academy level are joined as
        // play joins them.
        let ja = (self.editor.project.map.iter())
            .flat_map(|map| &map.rooms)
            .any(|room| matches!(room.source, level_data::map::RoomSource::Ja { .. }));
        let built = self.collision()?;
        let floor = studio_core::nav::edited(built.collision.nav_faces(), &boxes);
        let level = &built.collision.level;
        let radius = sim::walk::CLEARANCE * collision::UNIT;
        let walk = collision::nav::DEFAULT_WALK_RADIUS_M;
        if ja {
            let mut mesh = asset_ja::level_collision::joined_nav(&floor, level, radius, walk);
            asset_ja::level_collision::mark_joined(&mut mesh, level);
            return Some(mesh);
        }
        let rise = collision::nav::SEAM_RISE;
        let mut mesh = collision::nav::NavMesh::build_unmeasured(&floor, radius, walk, rise);
        mesh.mark(level);
        Some(mesh)
    }

    /// Whether the level's walls are not known, because its collision never
    /// built (`standing`).
    pub(crate) fn walls_missing(&self) -> bool {
        self.collision.is_none() && self.walls_failed.is_some()
    }

    /// The level as it stands still for the listener: its walls and its floor,
    /// with each door as the level starts, or every one that can open open.
    /// Also the count of changes it was built at. It is not built again while
    /// the project is being changed, which would hold up a drag.
    pub(crate) fn standing(
        &mut self,
        doors_open: bool,
    ) -> Option<(std::sync::Arc<kjk_game::sound::Standing>, u64)> {
        let changes = self.editor.changes();
        let old = self.collision.as_ref().is_none_or(|(at, _)| *at != changes);
        let settled = self.quiet >= SETTLE_FRAMES && !self.dragging;
        if old && settled && self.walls_failed != Some(changes) && self.collision().is_none() {
            self.walls_failed = Some(changes);
        }
        let (built, _) = self.collision.as_ref()?;
        let built = *built;
        if let Some((of, standing)) = &self.standing
            && *of == (built, doors_open)
        {
            return Some((standing.clone(), built));
        }
        // The walls and the floor are the same however the doors stand. A
        // project changed since is not built again here.
        let kept = (self.standing.take())
            .filter(|((at, _), _)| *at == built)
            .map(|(_, standing)| (standing.walls.clone(), standing.floor.clone()));
        let (walls, floor) = match kept {
            Some(kept) => kept,
            None => {
                let floor = (built == changes).then(|| self.floor_mesh()).flatten();
                let (_, module) = self.collision.as_ref()?;
                let walls = std::sync::Arc::new(module.collision.level.clone());
                (walls, floor.map(std::sync::Arc::new))
            }
        };
        let (_, module) = self.collision.as_ref()?;
        let mut doors = vec![0; walls.entities().count()];
        let mut shut = std::collections::BTreeSet::new();
        for entity in &module.collision.entities {
            let instance = module.area().instances.get(entity.entity as usize);
            if let Some(slot) = walls.slot(entity.entity)
                && let Some(instance) = instance
                && entity.kind == asset_odyssey::module::Kind::Door
            {
                doors[slot] = if doors_open {
                    walls.state(entity.entity).unwrap_or(0)
                } else {
                    instance.animation_state as u8
                };
                if doors[slot] == 0 {
                    shut.insert(entity.entity);
                }
            }
        }
        let standing = std::sync::Arc::new(kjk_game::sound::Standing {
            walls,
            doors,
            floor,
            shut,
        });
        self.standing = Some(((built, doors_open), standing.clone()));
        Some((standing, built))
    }

    /// The tag an entry goes by: its own, else its template's.
    pub(crate) fn tag_of(&self, entry: &Entry) -> String {
        if !entry.tag.is_empty() {
            return entry.tag.clone();
        }
        self.template_tag(entry.kind, &entry.template)
    }

    /// The tag the template `template` gives an object of `kind` that has
    /// none of its own.
    pub(crate) fn template_tag(&self, kind: Kind, template: &str) -> String {
        let restype = kind_restype(kind);
        self.template_gff(template, restype)
            .and_then(|gff| {
                gff.root
                    .bytes("Tag")
                    .map(|tag| String::from_utf8_lossy(tag).into_owned())
            })
            .unwrap_or_else(String::new)
    }
}

/// Built-in shipped lighting fixtures (`data/lights/fittings.toml`), read-only
/// in Studio (decision D23).
pub(crate) const SHIPPED_FITTINGS: &str = include_str!("../../../../data/lights/fittings.toml");
const SHIPPED_K1_KINDS: &str = include_str!("../../../../data/lights/k1.toml");
const SHIPPED_TSL_KINDS: &str = include_str!("../../../../data/lights/tsl.toml");
