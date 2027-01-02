//! Loads what the viewer draws through the resolver: one model (`kjk view`)
//! or every room of a module at its layout position (`kjk module`), with the
//! textures their meshes name.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::creature;
use asset_odyssey::hooks;
use asset_odyssey::model::{Matrix, MeshIr, ModelIr};
use asset_odyssey::module::{AreaGrass, AreaWeather, Kind, Missing, ModuleIr, Source};
use asset_odyssey::texture::TextureIr;
use asset_odyssey::weather::Fall;
use bevy::log::warn;
use bevy::math::{Vec2, Vec3};
use collision_odyssey::Surfaces;
use fmt_odyssey::ResType;
use fmt_odyssey::bwm::Walkmesh;
use fmt_odyssey::mdl::Model;
use fmt_odyssey::texture::texture_txi;
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::lights::{AreaLight, Fog};
use crate::model_fx::{Chunk, ModelFx};
use crate::stored_fill::LightmapFace;
use crate::weapons::{Arms, Owner};

/// What `Viewer::place_appearance` dresses a creature in: its
/// `appearance.2da` row, its body item and how it came to wear it, its
/// `heads.2da` row, and its headgear.
pub type Outfit<'a> = (
    u32,
    (Option<&'a str>, creature::Dressing),
    Option<u8>,
    Option<&'a str>,
);

/// A model placed in the scene at an offset, turned by `facing` radians
/// about Z (game space).
#[derive(Clone)]
pub struct Placed {
    pub ir: ModelIr,
    pub offset: [f32; 3],
    pub facing: f32,
    /// Rooms, and doors and placeables marked `Static`: reone lights them
    /// only with lights of dynamic type 1.
    pub is_static: bool,
    /// A transform inside the placement, applied first: a head sits at its
    /// body's `headhook` node (its rest transform).
    pub attach: Option<Matrix>,
    /// (index of the placed body, its node): the head follows that node as
    /// the body animates.
    pub hook: Option<(usize, usize)>,
    /// The model root's transform under the hook node (a saber hilt sits at
    /// its hand bolt); identity when `None`.
    pub hook_local: Option<Matrix>,
    /// The clip to loop, with the clips of the model's supermodel chain.
    pub clip: Option<Arc<AnimationIr>>,
    /// A creature's body and head: the env map its appearance asks for
    /// (`creature::EnvMap`). None for any other model.
    pub envmap: Option<WornEnvMap>,
    /// Its meshes' own glow stands in for the room's light, which the light
    /// probes give it under Enhanced lighting instead: a level editor
    /// project's Jedi Academy prop (`project_props`), lit where it stands.
    pub room_glow: bool,
}

/// The env map a creature's body and head ask for: the cube map they are
/// drawn with where their meshes' textures name none, none where the area
/// gives none. Their textures' alpha is that map's mask, never drawn
/// see-through (`crate::surface::worn_surface`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WornEnvMap(pub Option<String>);

impl WornEnvMap {
    /// The cube map's name, where there is one.
    pub fn name(this: Option<&WornEnvMap>) -> Option<&String> {
        this.and_then(|worn| worn.0.as_ref())
    }
}

impl Placed {
    /// `ir` at `offset` (game space), facing +X, lit as a moving thing.
    pub fn at(ir: ModelIr, offset: [f32; 3]) -> Placed {
        Placed {
            ir,
            offset,
            facing: 0.0,
            is_static: false,
            attach: None,
            hook: None,
            hook_local: None,
            clip: None,
            envmap: None,
            room_glow: false,
        }
    }
}

/// A module room for culling: which model draws it, what it sees, and its
/// walkable floor (world space) to tell which room a point is in.
pub struct RoomView {
    pub name: String,
    /// Index into `LoadedScene::models`; `None` when the model is missing.
    pub model: Option<usize>,
    pub visible: Vec<String>,
    /// The room's area has no VIS file. KOTOR 2 then turns its room culling
    /// off and draws every room from every room, so every room sees this one
    /// and this one sees every room (`fight_rooms::linked`).
    pub sees_all: bool,
    /// Empty for a room that is only seen (sky, backdrops, cutscene
    /// sets): the game ships it no walkmesh, or one without a walkable
    /// face, so nothing stands in it (reone takes an object's room from the walkable face under it).
    pub floor: Vec<[[f32; 3]; 3]>,
    /// Why the room's walkmesh could not be read; its floor is then empty
    /// for our reading, not the game's.
    pub floor_error: Option<String>,
}

/// What a room's or placeable's own clips and emitters do (`own_fx`): the
/// clips it plays, and what they and its MDL key beyond places and turns
/// (its emitters, its meshes' alpha and self-illumination).
#[derive(Clone)]
pub struct OwnFx {
    /// Index into `LoadedScene::models`.
    pub model: usize,
    pub plays: Plays,
    pub fx: Arc<ModelFx>,
    pub chunks: Arc<BTreeMap<String, Chunk>>,
}

/// A placeable's own clips and emitters, if it has any, from its model's
/// MDL as parsed and its IR (read by `resolver`, supermodels through
/// `cache`): object `object` placed in look `placed` (`own_fx`); its model
/// is the caller's to set. Its clips are its model's own and the clips its
/// looks play (`sim::look::clips`) its supermodel chain has, as the
/// executable finds a placeable's animation by name through the chain: a
/// "Sitting" placeable is a creature's model with no clip of its own.
pub(crate) fn placeable_fx(
    (cache, resolver): (&mut BTreeMap<String, Option<ModelIr>>, &Resolver),
    name: &str,
    parsed: &Model,
    ir: &ModelIr,
    (object, placed): (u32, u8),
) -> Option<OwnFx> {
    let fx = fx_through_chain_cached(resolver, name, parsed);
    let clips = crate::placeable_light::clips(cache, resolver, ir);
    (!clips.is_empty() || !fx.emitters.is_empty()).then(|| OwnFx {
        model: 0,
        plays: Plays::Look {
            object,
            placed,
            clips,
        },
        chunks: Arc::new(fx.chunks(resolver)),
        fx,
    })
}

/// The clips a model of the scene plays of itself.
#[derive(Clone)]
pub enum Plays {
    /// A room's `animloop…` clips, all looping at once as reone's area
    /// plays them, in the model's order (on a node two of them key, the
    /// later one's keys are shown [verify: reone's order is a hash map's]),
    /// and the `scriptloopNN` clips a script may start on it
    /// (`PlayRoomAnimation`), keyed by NN; `room` is `sim::room_key` of its
    /// name.
    Room {
        loops: Vec<Arc<AnimationIr>>,
        scripted: BTreeMap<u8, Arc<AnimationIr>>,
        room: u32,
    },
    /// A placeable's clips by lowercase name, the one its look picks
    /// playing (`own_fx`): object `object` of the area's instances, placed
    /// in look `placed` (`sim::look`; the look where no sim runs).
    Look {
        object: u32,
        placed: u8,
        clips: BTreeMap<String, Arc<AnimationIr>>,
    },
    /// A creature's body: posed by the cast (`cast`), whose clips key its
    /// emitters and its meshes' self-illumination and pass their `detonate`
    /// events (`scene::BodyClips`), as
    /// the executable draws a creature model's emitters (the welding
    /// droid's sparks, a broken war droid's).
    Body,
}

impl OwnFx {
    /// This placeable's, as model `model`, object `object` placed in look
    /// `placed`.
    pub fn placed_as(&self, model: usize, (object, placed): (u32, u8)) -> OwnFx {
        let plays = match &self.plays {
            Plays::Look { clips, .. } => Plays::Look {
                object,
                placed,
                clips: clips.clone(),
            },
            loops => loops.clone(),
        };
        OwnFx {
            model,
            plays,
            ..self.clone()
        }
    }
}

impl Plays {
    /// Every clip it may play.
    pub fn clips(&self) -> Box<dyn Iterator<Item = &Arc<AnimationIr>> + '_> {
        match self {
            Plays::Room {
                loops, scripted, ..
            } => Box::new(loops.iter().chain(scripted.values())),
            Plays::Look { clips, .. } => Box::new(clips.values()),
            Plays::Body => Box::new(std::iter::empty()),
        }
    }
}

#[derive(Default)]
pub struct LoadedScene {
    pub name: String,
    /// The game the scene's module is of. `None` for a scene that is no module
    /// of KOTOR or The Sith Lords.
    pub game: Option<Game>,
    pub models: Vec<Placed>,
    pub textures: BTreeMap<String, TextureIr>,
    /// The images `textures` were uploaded as, which the characters and
    /// placeables spawned later take again (`scene::SharedImages`).
    pub images: crate::scene::SharedImages,
    /// Texture names the meshes use but the install does not resolve, or
    /// that do not decode (`stand_in` says what is drawn instead).
    pub missing: Vec<String>,
    /// Body textures `appearance.2da` names that the install lacks (also in
    /// `missing`): those bodies keep their model's own textures.
    pub missing_body_textures: Vec<String>,
    /// For a module: where the player enters, and facing (x, y).
    pub entry: Option<([f32; 3], [f32; 2])>,
    /// Room models the layout names but the install lacks.
    pub missing_models: Vec<String>,
    /// Empty for a lone model.
    pub rooms: Vec<RoomView>,
    /// The rooms with `animloop…` clips or emitters of their own, and the
    /// placeables with clips or emitters (`own_fx`).
    pub own_fx: Vec<OwnFx>,
    /// Doors and placeables drawn (the last entries of `models`).
    pub instances: usize,
    /// Creatures drawn, and the ones whose look did not resolve.
    pub creatures: usize,
    pub creature_refusals: Vec<String>,
    /// Creatures whose idle clip is in no model of their chain.
    pub missing_clips: Vec<String>,
    /// One line per creature: models and hook positions (for checking).
    pub creature_notes: Vec<String>,
    /// Weapon models placed in creatures' hands.
    pub weapons: usize,
    /// The area's ambient light for objects without lightmaps.
    pub ambient: [f32; 3],
    /// The area's distance fog, when it has one.
    pub fog: Option<Fog>,
    /// The area's placed cameras (its GIT's), the shots a conversation's
    /// line may name.
    pub cameras: Vec<asset_odyssey::module::Camera>,
    /// `dialoganimations.2da`'s `CU_PB_Range` by row (metres, 0 where
    /// blank): how far the dialog camera's close-up pulls back from a
    /// speaker playing that row's talk clip.
    pub pull_backs: Vec<f32>,
    /// How the area's picture shows it (the minimap's), when it says.
    pub map: Option<asset_odyssey::map::AreaMap>,
    /// The conversations' camera models (`CameraModel`, whose `camerahook`
    /// carries an animated line's camera) and their cutscenes' stunt models
    /// (`StuntList`), by lowercase name.
    pub cutscene_models: BTreeMap<String, Arc<ModelIr>>,
    /// Scene model indices for placed placeables named by a staged dialogue's
    /// `StuntList`, even when the stunt model name is empty, so `prop_merge`
    /// keeps their root transform movable.
    pub stunt_placeables: std::collections::BTreeSet<usize>,
    /// Whether runtime lighting applies; a lone model (`kjk view`) has no
    /// area or lights and is drawn unlit.
    pub lit: bool,
    /// Saber blades, drawn each frame from their hilt.
    pub blades: Vec<BladeSpec>,
    /// Models shown only part of the time.
    pub shown: Vec<Shown>,
    /// Effects drawn around the camera each frame.
    pub effects: Effects,
    /// A module's doors, to open and close as the sim has them.
    pub doors: Vec<DoorView>,
    /// Each placed door and placeable's model index, by its object (its
    /// index in the area's instances): a cutscene moves the ones it names.
    pub instance_models: BTreeMap<u32, usize>,
    /// The lamps placed by hand (`lamps`), in the order the area lists them:
    /// each one's model index (`None` for one whose model did not read), and
    /// whether its glowing texture is a placeable's kind.
    pub lamps: Vec<(Option<usize>, bool)>,
    /// The area's sun as a mod sets it (`sun`), in place of the game's; `None`
    /// keeps the game's.
    pub sun: Option<level_data::area::Sun>,
    /// It is the room inside of a ship, so its sun shines into it through
    /// its windows alone (`exterior_sun`).
    pub windowed: bool,
    /// The place in the galaxy that its sky was made for, when it is in open space
    /// (`space_view`). A port on a planet has only the galaxy's time in it (`port_sky`).
    pub sky_at: Option<sim::InGalaxy>,
    /// A module's creatures, to move and animate as the sim has them.
    pub creature_views: Vec<CreatureView>,
    /// In a play scene, every character's weapon models (`weapons::arm`).
    pub arms: BTreeMap<Owner, Arms>,
    /// The area's grass, when its ARE has some (`grass`).
    pub grass: Option<SceneGrass>,
    /// How each room (as `rooms`) echoes: a row of `soundeax.2da`
    /// (`asset_odyssey::module::room_acoustics`).
    pub acoustics: Vec<u8>,
    /// What the area's weather goes by (none outside a module).
    pub weather: SceneWeather,
    /// The Jedi Academy ambient effects a mod places in the area, which play
    /// plays again and again (`ambient_fx`).
    pub ambient_effects: Vec<level_data::area::Effect>,
    /// A module's sound, read with it for the world's first frame
    /// (`ambience`); `None` where nothing plays it.
    pub sound: Option<crate::ambience::Preread>,
    /// The area's `DefaultEnvMap`: the env map of a body whose appearance
    /// asks for the area's (`creature::EnvMap::AreaDefault`).
    pub default_envmap: Option<String>,
    /// The area's exploration & combat camera styles (`camerastyle.2da`, `.are` `CameraStyle`).
    pub camera_styles: session::view_rig::AreaCameraStyles,
    /// The area's light probes (`light_probes`), made as it loads. Empty
    /// outside a module, and for an area with no lightmapped room mesh.
    pub probes: Arc<crate::light_probes::AreaProbes>,
    /// The area's sky as it was loaded. What a sun is now is `sky_now::SkyNow`.
    pub sky: crate::sky_now::SceneSky,
    /// Whether the area loaded with the options' Enhanced Lightmaps
    /// (`lighting_bakes::next_area` as it loaded). When the scene is drawn,
    /// the game's lighting follows it (`settings::follow_area`).
    pub lightmaps: bool,
    /// Whether the area is drawn under the baked trial
    /// (`crate::light_mode::baked_area` as it loaded). Under the options' Enhanced
    /// Lightmaps this is only an area with a bake the game accepted.
    pub baked: bool,
    /// The resolved fitted-lights mode for this scene (`crate::light_mode::Mode`),
    /// stored per scene so background loads never mutate a global (finding 9).
    pub lighting_mode: crate::light_mode::Mode,
    /// Merged Studio level data of the install that built this scene.
    pub level_data: Arc<crate::level_data::LevelData>,
    /// The area's remaster data, read from the profile's mods when the
    /// area loaded (`area_data`).
    pub area_data: Arc<crate::area_data::AreaData>,
    /// What the area was read from, kept for the fast paths of the flora
    /// (`rebuild_flora`) and the ground (`GroundJob`). None for a scene that
    /// is not a module's area.
    pub area_source: Option<AreaSource>,
    /// Whether a used bake of the area asks for its rooms' surfaces with no
    /// lightmap to be dark (`dark_unlit`).
    pub dark_unlit: bool,
    /// Whether a used bake of the area leaves the suns' direct light out of
    /// its lightmaps (`indirect.txt`, `indirect_bake`). The game then draws
    /// the suns over the bake itself.
    pub indirect_bake: bool,
    /// The lightmaps the game's data stores where the area shows a baked
    /// one in their place (`baked_lightmaps`), by name in lower case. The
    /// fitted lights are levelled against the stored light
    /// (`fitted_lights::level`), whichever lightmap the rooms show. Empty
    /// for an area that shows no bake.
    pub stored_lightmaps: BTreeMap<String, TextureIr>,
    /// What it takes to add the area's baked light up again for another
    /// light. None for a bake that is not split (`split_light`).
    pub relight: Option<Arc<Relight>>,
    /// Synthesized lightmaps loaded from `unlit_maps.txt` for room meshes that
    /// shipped without a lightmap, by name in lower case.
    pub unlit_lightmaps: BTreeSet<String>,
    /// Drawn room meshes with synthesized unlit lightmap coordinates applied,
    /// keyed by room model index in `models`.
    pub unlit_room_meshes: BTreeMap<usize, Arc<Vec<MeshIr>>>,
    /// What a viewer draws over the first model to show its loose parts.
    pub loose: Option<crate::loose_view::Loose>,
    /// The area water SDF texture and params prebuilt off the main thread.
    pub water_sdf: Option<(bevy::image::Image, crate::water_sdf::WaterSdfParams)>,
    /// The area's surroundings for missed reflections, read and blurred off
    /// the main thread, when a texture pack has a picture of them.
    pub surroundings: Option<crate::surroundings::Surroundings>,
    /// The area's ground and its mask (`ground`), when a mod of the profile
    /// has a ground file for it. Made off the main thread.
    pub ground: Option<Arc<crate::ground::AreaGround>>,
    /// The creatures that a mod describes, by their model (`creature_file`).
    pub creature_files: Arc<BTreeMap<String, Arc<crate::creature_file::CreatureFile>>>,
    /// The rock that takes over the area's cliff faces (`surface_walls`),
    /// when a mod of the profile has a material file. Read off the main
    /// thread.
    pub walls: Option<Arc<crate::surface_walls::AreaWalls>>,
    /// The floors' shapes and the water their basins hold (`floor_bake`),
    /// when the ground file has a `[shape]` table.
    pub floor_shapes: Option<Arc<crate::floor_bake::FloorShapes>>,
    /// The area's validated hanging plants rules and bake (`hanging`), when
    /// a mod of the profile supplies `flora/<area>.hanging.toml` and a
    /// matching `flora/<area>.hanging.bin`.
    pub hanging: Option<Arc<crate::hanging::LoadedHanging>>,
    /// The area's look file (`look_file::Look`), when a mod of the profile
    /// has one (`area_data`).
    pub look: Option<Arc<crate::look_file::Look>>,
    /// What rendering made from the area off the main thread: the fitted
    /// lights, the rain's map and runoff, the fog's beam maps
    /// (`area_builds`).
    pub builds: crate::area_builds::AreaBuilds,
}

/// What an area's weather goes by (`weather`).
#[derive(Default)]
pub struct SceneWeather {
    /// The ARE's weather chances and wind.
    pub area: AreaWeather,
    /// The area's resref, which its weather rolls go by (`weather::draw`).
    pub resref: String,
    /// Whether each room (as `LoadedScene::rooms`) keeps the weather out
    /// (the ARE's `DisableWeather`).
    pub dry_rooms: Vec<bool>,
    /// The model the area's rain or snow falls from, when it has a chance
    /// of either.
    pub model: Option<Arc<WeatherModel>>,
    /// What the area's lightning plays, when it has a chance of it
    /// (`crate::weather_data::Lightning`).
    pub lightning: Option<Arc<crate::weather_data::Lightning>>,
}

/// The model an area's rain or snow falls from, the fall it draws, and its
/// textures.
pub struct WeatherModel {
    pub fall: Fall,
    pub model: crate::fx_model::Model,
    pub textures: BTreeMap<String, TextureIr>,
}

/// KOTOR 2's install, which lends KOTOR 1 its weather: KOTOR 1 has no
/// rain, snow or lightning models, nor thunder. kjk requires both games,
/// and the models are read from the player's own KOTOR 2. A KOTOR 1 area
/// a project gives a chance of rain, snow or lightning then has it.
fn lent_weather() -> Option<Arc<crate::installs::Install>> {
    crate::installs::open_played(&crate::discover(), Game::Kotor2)
        .inspect_err(|why| warn!("KOTOR 2's weather is not lent to KOTOR 1: {why}"))
        .ok()
}

/// What an area's lightning plays (`crate::weather_data::lightning`): from the area's
/// own game where it has the lightning's model, else from KOTOR 2's
/// (`lent_weather`), with KOTOR 2's thunder.
fn weather_lightning(
    resolver: &Resolver,
    game: Game,
    weather: &AreaWeather,
) -> Option<crate::weather_data::Lightning> {
    if weather.lightning == 0 {
        return None;
    }
    let own = parsed(resolver, crate::weather_data::LIGHTNING_MODEL)
        .ok()
        .flatten()
        .is_some();
    if game == Game::Kotor2 || own {
        return crate::weather_data::lightning(resolver, game, weather);
    }
    let tsl = lent_weather()?;
    crate::weather_data::lightning(tsl.base().ok()?, Game::Kotor2, weather)
}

/// The weather model of an area with `weather`: `fx_rain` while it has a
/// chance of rain (rain wins), else `fx_snow` while it has one of snow; none
/// for an area with neither (the executable makes no rain objects without a
/// rain chance: Malachor's lightning falls on nothing) or an install without
/// the model.
fn weather_model(resolver: &Resolver, weather: &AreaWeather) -> Option<WeatherModel> {
    let (fall, name) = match (weather.rain, weather.snow) {
        (0, 0) => return None,
        (0, _) => (Fall::Snow, "fx_snow"),
        _ => (Fall::Rain, "fx_rain"),
    };
    let model = crate::fx_model::load(resolver, name, false)?;
    let textures = crate::fx_model::textures(resolver, std::iter::once(&model));
    Some(WeatherModel {
        fall,
        model,
        textures,
    })
}

/// One room's grass: its tufts (world, game space), the lightmap of the
/// walkmesh they stand on, and the room's origin (game space), from which
/// the room's meshes judge which lights reach them, and each tuft's ground
/// light (`grass::ground_light`).
#[derive(Debug, Clone, PartialEq)]
pub struct GrassPatch {
    pub room: usize,
    pub tufts: Vec<asset_odyssey::grass::Tuft>,
    pub lightmap: Option<String>,
    pub origin: [f32; 3],
    pub ground: Vec<[f32; 3]>,
    /// The new lightmap of the room's override under the grass, where the
    /// walkmesh has none (`grass::ground_lightmap`). Its tufts'
    /// `lightmap_uv` are then their places on it. Only the Ultra path reads
    /// it.
    pub ground_lightmap: Option<String>,
    /// The Ultra path's blade tufts (`grass_blades`): placed by the same
    /// rules at the blades' density, and each one's ground light. `None`
    /// when the area draws no blades.
    pub blades: Option<BladeTufts>,
}

/// What an area was read from: the module's resolver and the area
/// (`LoadedScene::area_source`).
#[derive(Clone)]
pub struct AreaSource {
    resolver: Resolver,
    /// A draw makes it anew, so it tells the scene drawn (`redo`).
    pub(crate) area: Arc<asset_odyssey::module::AreaIr>,
}

/// A patch's tufts for the Ultra path's blades (`GrassPatch::blades`).
#[derive(Debug, Clone, PartialEq)]
pub struct BladeTufts {
    pub tufts: Vec<asset_odyssey::grass::Tuft>,
    pub ground: Vec<[f32; 3]>,
    /// Each tuft's place among the area's water, obstacles and paths
    /// (`grass_blades::Fields`), which choose its plant.
    pub fields: Vec<crate::grass_blades::Fields>,
    /// Each tuft's layer of the area's flora (`flora::Flora::layers`); 0
    /// for a prototype shape's.
    pub layer: Vec<u8>,
    /// The texture drawn on the floor under each tuft and the tuft's place
    /// on it (`grass::ground_texture`), when a kind of the flora takes the
    /// floor's colour (`flora::Kind::floor`); empty otherwise.
    pub floor: Vec<Option<(String, [f32; 2])>>,
}

/// The area's grass as drawn: its texture and quad size, its colours, the
/// `WindPower` that sways it, and each room's patch. A texture the install
/// lacks leaves no patches (`missing_texture`).
#[derive(Debug, Clone, PartialEq)]
pub struct SceneGrass {
    pub texture: String,
    pub quad_size: f32,
    pub ambient: Vec3,
    pub diffuse: Vec3,
    pub emissive: Vec3,
    pub wind: f32,
    pub patches: Vec<GrassPatch>,
    pub missing_texture: bool,
    /// The area's flora (`flora`), when it has a file.
    pub flora: Option<crate::flora::Shared>,
    /// The flora's shapes and chosen kinds, when they were made already in
    /// the background (`FloraJob`); the grass makes them itself otherwise.
    pub prepared: Option<crate::grass_load::Prepared>,
}

impl SceneGrass {
    /// `grass` without its patches yet; `missing_texture` when the install
    /// has neither a TPC nor a TGA of its name.
    fn of(resolver: &Resolver, grass: &AreaGrass, wind: i32) -> SceneGrass {
        let texture = grass.texture.to_ascii_lowercase();
        let found = [ResType::TPC, ResType::TGA]
            .into_iter()
            .any(|kind| resolver.find(&texture, kind).is_some());
        let colour = |packed: u32| Vec3::from_array(unpack_colour(packed));
        SceneGrass {
            texture,
            quad_size: grass.quad_size,
            ambient: colour(grass.ambient),
            diffuse: colour(grass.diffuse),
            emissive: colour(grass.emissive),
            wind: wind as f32,
            patches: Vec::new(),
            missing_texture: !found,
            flora: None,
            prepared: None,
        }
    }

    /// The same grass with no tufts.
    fn without_patches(&self) -> SceneGrass {
        SceneGrass {
            texture: self.texture.clone(),
            patches: Vec::new(),
            flora: self.flora.clone(),
            prepared: None,
            ..*self
        }
    }

    /// The textures it draws with: its own and its patches' lightmaps.
    fn textures(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.texture).chain(
            self.patches
                .iter()
                .filter_map(|patch| patch.lightmap.as_ref()),
        )
    }
}

/// The haze of the area's far view (`distance_file`). `game_distance` says
/// why a file does not read.
fn far_haze(area_data: &crate::area_data::AreaData) -> Option<crate::distance_file::Haze> {
    let mods: Vec<&std::path::Path> = area_data.mod_dirs().collect();
    let (_, file) = crate::distance_file::find(mods.into_iter(), area_data.area())?.ok()?;
    file.haze.filter(|haze| haze.area)
}

impl LoadedScene {
    /// The textures whose pixels the grass, the flora and the hanging plants
    /// read again after the spawn, because they are made again when the
    /// lighting changes or a flora file is edited: the grass's own picture,
    /// the lightmaps of its patches and of the hanging plants, and the floors
    /// whose colour the plants' feet take. Every other texture's pixels are
    /// let go of once the graphics card has them.
    pub fn plant_textures(&self) -> std::collections::HashSet<String> {
        let mut names = std::collections::HashSet::new();
        if let Some(grass) = &self.grass {
            names.insert(grass.texture.clone());
            for patch in &grass.patches {
                names.extend(patch.lightmap.iter().cloned());
                names.extend(patch.ground_lightmap.iter().cloned());
                for (floor, _) in (patch.blades.iter())
                    .flat_map(|blades| &blades.floor)
                    .flatten()
                {
                    if !names.contains(floor) {
                        names.insert(floor.clone());
                    }
                }
            }
        }
        if let Some(hanging) = &self.hanging {
            names.extend(hanging.bake.lightmaps.iter().cloned());
        } else if self.area_data.hanging_file().is_some() {
            // A stale bake is not loaded here, but the hanging plants still
            // draw it from its file, on any of the rooms' lightmaps.
            let meshes = self.models.iter().flat_map(|placed| &placed.ir.meshes);
            for lightmap in meshes.filter_map(|mesh| mesh.lightmap.as_ref()) {
                if !names.contains(lightmap) {
                    names.insert(lightmap.clone());
                }
            }
        }
        names
    }

    /// The textures of the sky's ships, whose pixels are kept, because the
    /// ships are made again when the time of day changes.
    pub fn ship_textures(&self) -> Vec<String> {
        let Some(sky) = self.area_data.sky() else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for model in sky.traffic.kinds.iter().filter_map(|k| k.model.as_ref()) {
            let Some((room, nodes)) = model.split_once('/') else {
                names.extend(
                    (self.area_data.ships().get(model))
                        .into_iter()
                        .flat_map(|ship| ship.textures()),
                );
                continue;
            };
            let Some(placed) = (self.rooms.iter())
                .find(|view| view.name.eq_ignore_ascii_case(room))
                .and_then(|view| self.models.get(view.model?))
            else {
                continue;
            };
            let own = crate::replacement::draw_meshes(&self.area_data, &placed.ir, true);
            let meshes = own.as_deref().unwrap_or(&placed.ir.meshes);
            let of_ship = |node: usize| {
                (placed.ir.nodes.get(node))
                    .is_some_and(|node| nodes.split('+').any(|n| node.name.eq_ignore_ascii_case(n)))
            };
            names.extend(
                (meshes.iter())
                    .filter(|mesh| of_ship(mesh.node))
                    .filter_map(|mesh| mesh.texture.clone()),
            );
        }
        names
    }

    /// The area's light, with its fog as its look file sets it
    /// (`look_file::look_fog`).
    pub fn area_light(&self) -> AreaLight {
        AreaLight {
            ambient: self.ambient,
            fog: crate::look_file::look_fog(
                self.fog,
                crate::look_file::Look::area(self.look.as_deref()),
            ),
            shadowed: self.lit,
            probed: self.lit,
            dark_unlit: self.baked && self.dark_unlit,
            baked: self.baked,
            fitted: crate::light_mode::wanted_in_mode(self.lighting_mode),
            windowed: self.windowed,
        }
    }
}

/// A door drawn in the scene: which object of the module it is (its index
/// in the area's instances), its model, and its clips.
pub struct DoorView {
    pub object: u32,
    pub model: usize,
    /// `opening1`, `opening2`, `closing1`, `closing2`, from the model or its
    /// supermodels.
    pub opening: [Option<Arc<AnimationIr>>; 2],
    pub closing: [Option<Arc<AnimationIr>>; 2],
    /// `busted`, played once blows break it, for a door whose
    /// `genericdoors` row names it (`Instance::busted`).
    pub busted: Option<Arc<AnimationIr>>,
    /// What its clips key beyond places and turns: its meshes' alpha.
    pub fx: Option<Arc<ModelFx>>,
}

/// A creature drawn in the scene: which object of the module it is (its
/// index in the area's instances), its body model, and what it is animated
/// with. A humanoid body (one with the humanoid skeleton the rig maps,
/// `asset_ja::rig::is_humanoid`: the bodies of appearance model type `B`,
/// and full bodies of type `F` such as the Sith soldiers') takes JA's
/// animations through the rig, its fingers held as its idle clip's first
/// frame holds them; any other plays its own KOTOR clips (reone's names: a
/// creature type `S` or `L` has its own `c…` set).
pub struct CreatureView {
    pub object: u32,
    pub body: usize,
    pub humanoid: bool,
    pub clips: CreatureClips,
    /// The models of the weapons in its right and left weapon slots.
    pub weapons: [Option<usize>; 2],
    /// Whether each weapon slot holds a lightsaber, `None` when that is not
    /// known (`weapons::arm`).
    pub weapon_sabers: [Option<bool>; 2],
    /// Its sound set's death line, by its sound's name, and the clip.
    pub cry: Option<(String, audio::Clip)>,
    /// Its sound set (`soundset.2da` row), whose other lines are read
    /// when said (`ambience`).
    pub sound_set: Option<u16>,
    /// Its body's emitters (`Plays::Body`, as model `body`), if it has any.
    pub fx: Option<OwnFx>,
    /// How far its body leans with the floor (`creature::ground_tilt`).
    pub ground_tilt: f32,
    /// How far its head turns up or down as it looks at someone
    /// (`creature::head_arc_v`), where its row gives it.
    pub head_arc_v: Option<f32>,
    /// Its appearance turns off the injured clips
    /// (`creature::injured_anim_off`).
    pub injured_anim_off: bool,
    /// The alignment it was dressed for (`alignment_look`); none for a
    /// look without a head, which its alignment does not change.
    pub aligned: Option<creature::Aligned>,
    /// Its template is a hologram's (`CreatureLook::hologram`): it is drawn
    /// as one (`holo_view`).
    pub hologram: bool,
    /// How the clips of its body's chain may move its hung head's rigid
    /// nodes (`head_rigid_in_chain`).
    pub head_rigid: HeadRigid,
}

/// How the clips of a body's chain may move the rigid nodes of the head hung
/// on it (`head_rigid_in_chain`). `Face::new` binds the body's clips on the
/// head by it. Each field is `None` when the head has no such node, which is
/// the common case.
#[derive(Clone, Default)]
pub struct HeadRigid {
    pub lids: Option<crate::model_file::LidGain>,
    /// Lowercase names of the head's nodes that carry a rigid (unskinned)
    /// mesh whose rest frame diverges too far from a supermodel in the
    /// body's chain. `Face::new` skips binding any clip that keys them.
    pub unsafe_nodes: Option<Arc<std::collections::HashSet<String>>>,
    /// The head's nodes that carry a rigid mesh of their own and whose rest
    /// is turned from the rest of the same node in the body or a supermodel.
    /// Each comes with that model's rest
    /// (`asset_odyssey::anim::rigid_rest_turns`). `Face::new` holds such a
    /// node at the head's own rest when a clip keys it at that rest only.
    pub rest_turns: Option<Arc<RestTurns>>,
}

/// Node names (lowercase), each with the rests that clips may key it at, as
/// `asset_odyssey::anim::rigid_rest_turns` gives them.
pub type RestTurns = HashMap<String, Vec<[f32; 4]>>;

/// The KOTOR clips a creature's state picks, from its model or its
/// supermodels; `None` where the chain has none.
#[derive(Default)]
pub struct CreatureClips {
    pub pause: Option<Arc<AnimationIr>>,
    pub walk: Option<Arc<AnimationIr>>,
    pub run: Option<Arc<AnimationIr>>,
    pub die: Option<Arc<AnimationIr>>,
    pub dead: Option<Arc<AnimationIr>>,
    /// Getting up from its dead clip (KOTOR's `getupdead`: a knocked-out
    /// party member revived).
    pub getup: Option<Arc<AnimationIr>>,
    /// Its clips for scripts' animations, by `ANIMATION_…` constant
    /// (`acting::clips`).
    pub acted: Vec<(u16, Arc<AnimationIr>)>,
    /// The metres its walk and run cycles cover (`appearance.2da`): a
    /// humanoid's gait (`gait`), another's walk and run (`cast::Clips`).
    pub strides: [f32; 2],
    /// A creature model (type S or L, `creature::creature_model`): its own
    /// `c…` names, and no wield's ready stance in a fight.
    pub creature: bool,
    /// The solver of a humanoid body's robe skirts and capes, where the
    /// solver moves them (`loose_parts::worn`).
    pub(crate) loose: Option<Arc<crate::loose_parts::Model>>,
}

/// Effects the scene draws each frame, facing the camera: JA's FX
/// primitives and the cgame's own. Places are Quake units in game space
/// (metres / `asset_ja::UNIT`); times are the clip's milliseconds, over
/// `period`, and each frame shows what the last client frame (`frame_ms`
/// apart) drew.
#[derive(Debug, Clone, Default)]
pub struct Effects {
    pub period_ms: f32,
    /// Client frames fall every `frame_ms` from `frame_origin_ms`.
    pub frame_ms: f32,
    pub frame_origin_ms: f32,
    pub items: Vec<Effect>,
    /// How each shader the items name blends (its texture is in
    /// `LoadedScene::textures` under the shader's name).
    pub blends: BTreeMap<String, EffectBlend>,
    /// The model a push's or pull's distortion is drawn with (JA's
    /// `models/weaphits/testboom.md3`): positions (units), texture
    /// coordinates, triangles.
    pub refraction_model: Option<EffectModel>,
}

/// A model drawn by an effect: positions (units), texture coordinates,
/// triangles.
pub type EffectModel = (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[u32; 3]>);

/// How an effect shader's (first) stage blends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectBlend {
    /// `blendFunc GL_ONE GL_ONE`, `rgbGen vertex`: the colour adds.
    Add,
    /// `blendFunc GL_SRC_ALPHA GL_ONE_MINUS_SRC_ALPHA`, `rgbGen vertex`
    /// (and so `alphaGen vertex`): tinted and faded by the vertex colour.
    Alpha,
    /// `blendFunc GL_DST_COLOR GL_SRC_COLOR`, no `rgbGen`: twice the texture
    /// times what is behind, so mid grey leaves it as it is, darker texels
    /// darken it and lighter ones brighten it (JA's burn marks); the vertex
    /// colour does not show.
    Modulate,
}

/// One effect.
#[derive(Debug, Clone)]
pub enum Effect {
    /// A primitive of JA's FX system (`asset_ja::fx`).
    Fx(asset_ja::fx::Spawned),
    /// A cgame puff (`LE_PUFF`): a sprite drifting sideways across the view
    /// at `speed` units/s (the view's left), growing from 8 to `radius` + 8
    /// and darkening to nothing over its life.
    Puff {
        start_ms: f32,
        end_ms: f32,
        origin: [f32; 3],
        speed: f32,
        radius: f32,
        rotation: f32,
        colour: [u8; 3],
        shader: String,
    },
    /// A push's or pull's distortion (JA renders it to a
    /// texture): the refraction model at the hand, facing the view, for
    /// `start_ms` to `end_ms`; `path` is the hand every client frame.
    Refraction {
        start_ms: f32,
        end_ms: f32,
        pull: bool,
        path: Vec<(f32, [f32; 3])>,
    },
}

/// A model shown only within some stretches of its clip.
#[derive(Debug, Clone)]
pub struct Shown {
    pub model: usize,
    /// (from, to) seconds.
    pub ranges: Vec<(f32, f32)>,
    /// The clip period the ranges repeat over.
    pub period: f32,
    /// For a model that moves on its own (a thrown saber): its root's
    /// transform in scene space at times (seconds), interpolated; empty to
    /// stay where it is placed.
    pub path: Vec<(f32, Matrix)>,
}

/// A saber blade: the hilt model it grows from, its bolt in the hilt's
/// space, size in metres, and the glow and core shader names (their
/// textures are in `LoadedScene::textures` under those names).
#[derive(Debug, Clone)]
pub struct BladeSpec {
    pub model: usize,
    pub origin: [f32; 3],
    pub dir: [f32; 3],
    pub length: f32,
    pub radius: f32,
    pub glow: String,
    pub core: String,
    /// The blade's length over the clip, (seconds, Quake units), linear
    /// between keys; empty for a blade always at `length`.
    pub extend: Vec<(f32, f32)>,
    /// The clip period `extend` and `trail` repeat over.
    pub period: f32,
    /// The blade's path for its trail, one key per client frame; empty for
    /// no trail.
    pub trail: Vec<TrailKey>,
    /// The trail's shader (its texture is in `LoadedScene::textures`).
    pub trail_texture: String,
    /// The trail's colour (0 to 1).
    pub trail_color: [f32; 3],
    /// (from, to) seconds of the period in which the blade is drawn; empty
    /// for always.
    pub shown: Vec<(f32, f32)>,
    /// Lit and trailed each frame as `scene::LiveBlades` says (a play
    /// scene's blades, from the snapshots), instead of by the clip.
    pub live: bool,
    /// The KOTOR blade texture whose colour the blade takes, for a colour
    /// JA has no blade of (`SaberColor::of_texture`); its glow and core are
    /// then JA's blue ones recoloured.
    pub own: Option<String>,
    /// The blade a mod ships with its hilt, drawn in place of JA's glow and
    /// core: its planes, core and glow meshes, in the hilt's space, with
    /// their own textures (`weapons::kotor_blades`). It grows and shrinks
    /// along the blade as JA's does and reaches as far. Empty for a blade
    /// drawn as JA's.
    pub meshes: Vec<MeshIr>,
    /// The blade's own planes as the games draw them, in the hilt's space.
    /// They are drawn in place of JA's glow and core when their textures
    /// need it (`weapons::blade_planes`), which no blade of the games does.
    pub planes: Vec<MeshIr>,
    /// How far the shipped blade's core reaches from `origin` along `dir`
    /// (metres; its glow and planes when it has no core): it is drawn
    /// stretched along the blade so the core ends where the blade does.
    /// 0 for a blade drawn as JA's.
    pub reach: f32,
    /// How far past `origin` the hilt's guard reaches (metres): metal around
    /// most of the blade, as on KOTOR's short and double-bladed hilts. The
    /// blade's glow and coloured edge start at its end, and only the white
    /// core shows inside it. 0 for a hilt without one.
    pub guard: f32,
    /// For a crossguard's side blade, the main blade it is lit with (its
    /// index among the hilt's blades); `None` for a main blade
    /// (`weapons::kotor_blades`).
    pub follows: Option<usize>,
    /// True for a non-lightsaber melee weapon (e.g. a vibroblade with a slash
    /// VFX mesh) whose `FLAG_SABER` nodes should emit only a swing trail,
    /// never a lit lightsaber beam or glow meshes.
    pub trail_only: bool,
}

impl BladeSpec {
    /// A blade always at full length, untrailed, in `color` (its trail
    /// JA's `saberblur`), on model 0 for the caller to set.
    pub fn new(
        origin: [f32; 3],
        dir: [f32; 3],
        length: f32,
        radius: f32,
        color: SaberColor,
    ) -> BladeSpec {
        BladeSpec {
            model: 0,
            origin,
            dir,
            length,
            radius,
            glow: color.glow(),
            core: color.core(),
            extend: Vec::new(),
            period: 0.0,
            trail: Vec::new(),
            trail_texture: SaberColor::TRAIL.into(),
            trail_color: color.trail(),
            shown: Vec::new(),
            live: false,
            own: None,
            meshes: Vec::new(),
            planes: Vec::new(),
            reach: 0.0,
            guard: 0.0,
            follows: None,
            trail_only: false,
        }
    }
}

/// JA's saber colours (its blade colours): each has its blade's glow and
/// core shaders and its trail's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaberColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl SaberColor {
    pub const ALL: [SaberColor; 6] = [
        SaberColor::Red,
        SaberColor::Orange,
        SaberColor::Yellow,
        SaberColor::Green,
        SaberColor::Blue,
        SaberColor::Purple,
    ];

    /// Every colour's trail shader.
    pub const TRAIL: &str = "gfx/effects/sabers/saberblur";

    /// The JA colour of a KOTOR blade texture, by the colour its name gives
    /// (`w_lsabre<colour>01`; both games' are blue, red, gold, yelo, gren,
    /// purp and turq, TSL's dgrn and silv too): JA has blue, red, yellow,
    /// green and purple. `None` for the others (gold, turquoise, dark green,
    /// silver: TSL's bronze, cyan, viridian and silver crystals, and any
    /// name we do not know), which take the texture's own colour on JA's
    /// blade (`weapons::own_colour`).
    pub fn of_texture(texture: &str) -> Option<SaberColor> {
        let texture = texture.to_ascii_lowercase();
        let name = texture.strip_prefix("w_lsabre").unwrap_or(&texture);
        [
            ("blue", SaberColor::Blue),
            ("red", SaberColor::Red),
            ("yelo", SaberColor::Yellow),
            ("gren", SaberColor::Green),
            ("purp", SaberColor::Purple),
        ]
        .into_iter()
        .find(|(colour, _)| name.starts_with(colour))
        .map(|(_, color)| color)
    }

    fn name(self) -> &'static str {
        match self {
            SaberColor::Red => "red",
            SaberColor::Orange => "orange",
            SaberColor::Yellow => "yellow",
            SaberColor::Green => "green",
            SaberColor::Blue => "blue",
            SaberColor::Purple => "purple",
        }
    }

    pub fn glow(self) -> String {
        format!("gfx/effects/sabers/{}_glow", self.name())
    }

    pub fn core(self) -> String {
        format!("gfx/effects/sabers/{}_line", self.name())
    }

    pub fn trail(self) -> [f32; 3] {
        let rgb = match self {
            SaberColor::Red => [255.0, 0.0, 0.0],
            SaberColor::Orange => [255.0, 64.0, 0.0],
            SaberColor::Yellow => [255.0, 255.0, 0.0],
            SaberColor::Green => [0.0, 255.0, 0.0],
            SaberColor::Blue => [0.0, 64.0, 255.0],
            SaberColor::Purple => [220.0, 0.0, 255.0],
        };
        rgb.map(|c| c / 255.0)
    }
}

/// Where a blade was at a moment (game space), and how long the trail
/// segment ending there lasts (0: none).
#[derive(Debug, Clone, Copy)]
pub struct TrailKey {
    pub time: f32,
    pub base: [f32; 3],
    pub tip: [f32; 3],
    pub life_ms: f32,
}

/// The ambient light (grey 0.2) of an area that sets none. Our chosen level.
const DEFAULT_AMBIENT: [f32; 3] = [0.2; 3];

fn game_of(key: &str) -> Result<Game, String> {
    Game::from_key(key)
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("use k1 or tsl".into())
}

pub fn resolver(
    discovery: &Discovery,
    game: Game,
    module: Option<&str>,
) -> Result<Resolver, String> {
    crate::installs::open(discovery, game)?.resolver(module)
}

/// A texture's facts without decoding its pixels: TPC first, then TGA,
/// with a loose TXI replacing the TPC's own. Also whether it is a cube map
/// and how many flip-book frames it has.
#[cfg(feature = "probes")]
pub fn texture_facts(
    resolver: &Resolver,
    name: &str,
) -> Option<(asset_odyssey::texture::TextureFacts, bool, usize)> {
    let parsed = resolver.texture(name)?;
    let txi = texture_txi(Some(&parsed), |restype| resolver.read(name, restype));
    let alpha = parsed.has_alpha();
    let mut facts =
        asset_odyssey::texture::TextureFacts::from_txi(txi.as_ref().unwrap_or(&parsed.txi), alpha);
    facts.all_transparent = parsed.all_transparent();
    let cube = parsed.cube && parsed.layers.len() == 6;
    let frames = if parsed.cube { 1 } else { parsed.layers.len() };
    Some((facts, cube, frames))
}

/// The texture the games would pick for a name: the highest layer's TPC or
/// TGA, TPC first within a layer (`Resolver::find_any`).
/// One that is there but does not read is warned of, once a name, and
/// drawn as a missing one. One larger than the GPU takes is reduced to fit
/// (`scene::fit_to_gpu`).
type LocationKey = vfs::resolver::LocationCacheKey;
type TextureKey = (LocationKey, Option<LocationKey>);
type ModelFileKey = (LocationKey, Option<LocationKey>);
type ModelFxKey = (ModelFileKey, Vec<Option<ModelFileKey>>);

struct LruNode<K, V> {
    key: K,
    value: V,
    bytes: usize,
    prev: Option<usize>,
    next: Option<usize>,
}

/// O(1) lookup, promotion, insertion and eviction LRU cache with optional byte
/// cap and non-reordering `peek()` for speculative background reads.
pub(crate) struct LruCache<K, V> {
    index: HashMap<K, usize>,
    slots: Vec<Option<LruNode<K, V>>>,
    free: Vec<usize>,
    /// Least recently used node index.
    head: Option<usize>,
    /// Most recently used node index.
    tail: Option<usize>,
    len: usize,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    hits: u64,
    misses: u64,
    evictions: u64,
}

/// Telemetry snapshot for a single viewer LRU cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LruStats {
    pub entries: usize,
    pub total_bytes: usize,
    pub max_entries: usize,
    pub max_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

/// Telemetry snapshot across all process-wide viewer LRU caches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewerCacheStats {
    pub parsed_models: LruStats,
    pub model_irs: LruStats,
    pub model_fx: LruStats,
    pub textures: LruStats,
    pub companion_textures: LruStats,
}

impl ViewerCacheStats {
    pub fn total_bytes(&self) -> usize {
        self.parsed_models.total_bytes
            + self.model_irs.total_bytes
            + self.model_fx.total_bytes
            + self.textures.total_bytes
            + self.companion_textures.total_bytes
    }

    pub fn total_evictions(&self) -> u64 {
        self.parsed_models.evictions
            + self.model_irs.evictions
            + self.model_fx.evictions
            + self.textures.evictions
            + self.companion_textures.evictions
    }
}

impl<K: Eq + Hash + Clone, V> LruCache<K, V> {
    pub(crate) fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            index: HashMap::new(),
            slots: Vec::new(),
            free: Vec::new(),
            head: None,
            tail: None,
            len: 0,
            total_bytes: 0,
            max_entries,
            max_bytes,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    fn stats(&self) -> LruStats {
        LruStats {
            entries: self.len,
            total_bytes: self.total_bytes,
            max_entries: self.max_entries,
            max_bytes: self.max_bytes,
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&K, &V, usize)> {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref().map(|n| (&n.key, &n.value, n.bytes)))
    }

    /// Non-reordering O(1) lookup for speculative reads (never refreshes LRU
    /// recency of entries the active area may no longer use).
    fn peek(&self, key: &K) -> Option<&V> {
        let &slot = self.index.get(key)?;
        self.slots[slot].as_ref().map(|n| &n.value)
    }

    fn detach(&mut self, idx: usize) {
        let (prev, next) = {
            let node = self.slots[idx].as_mut().expect("live LRU slot");
            let prev = node.prev.take();
            let next = node.next.take();
            (prev, next)
        };
        match prev {
            Some(p) => self.slots[p].as_mut().expect("prev LRU slot").next = next,
            None => self.head = next,
        }
        match next {
            Some(n) => self.slots[n].as_mut().expect("next LRU slot").prev = prev,
            None => self.tail = prev,
        }
    }

    fn push_tail(&mut self, idx: usize) {
        let old_tail = self.tail;
        {
            let node = self.slots[idx].as_mut().expect("live LRU slot");
            node.prev = old_tail;
            node.next = None;
        }
        match old_tail {
            Some(t) => self.slots[t].as_mut().expect("tail LRU slot").next = Some(idx),
            None => self.head = Some(idx),
        }
        self.tail = Some(idx);
    }

    fn pop_head(&mut self) -> Option<LruNode<K, V>> {
        let idx = self.head?;
        self.detach(idx);
        let node = self.slots[idx].take().expect("head LRU slot");
        self.index.remove(&node.key);
        self.free.push(idx);
        self.len -= 1;
        self.total_bytes = self.total_bytes.saturating_sub(node.bytes);
        Some(node)
    }

    pub(crate) fn get(&mut self, key: &K) -> Option<&V> {
        let Some(&idx) = self.index.get(key) else {
            self.misses += 1;
            return None;
        };
        self.hits += 1;
        if self.tail != Some(idx) {
            self.detach(idx);
            self.push_tail(idx);
        }
        self.slots[idx].as_ref().map(|n| &n.value)
    }

    fn retain_keys(&mut self, mut keep: impl FnMut(&K) -> bool) {
        let mut cursor = self.head;
        while let Some(idx) = cursor {
            let next = self.slots[idx].as_ref().expect("live LRU slot").next;
            let should_keep = keep(&self.slots[idx].as_ref().expect("live LRU slot").key);
            if !should_keep {
                self.detach(idx);
                let node = self.slots[idx].take().expect("live LRU slot");
                self.index.remove(&node.key);
                self.free.push(idx);
                self.len -= 1;
                self.total_bytes = self.total_bytes.saturating_sub(node.bytes);
            }
            cursor = next;
        }
    }

    fn clear(&mut self) {
        self.index.clear();
        self.slots.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
        self.len = 0;
        self.total_bytes = 0;
    }

    pub(crate) fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some(&idx) = self.index.get(&key) {
            self.detach(idx);
            if let Some(node) = self.slots[idx].as_mut() {
                self.total_bytes = self.total_bytes.saturating_sub(node.bytes);
                node.value = value;
                node.bytes = bytes;
                self.total_bytes = self.total_bytes.saturating_add(bytes);
            }
            self.push_tail(idx);
        } else {
            while self.len >= self.max_entries
                || (self.max_bytes > 0
                    && self.len > 0
                    && self.total_bytes.saturating_add(bytes) > self.max_bytes)
            {
                if self.pop_head().is_some() {
                    self.evictions += 1;
                } else {
                    break;
                }
            }
            let node = LruNode {
                key: key.clone(),
                value,
                bytes,
                prev: None,
                next: None,
            };
            let idx = if let Some(free_idx) = self.free.pop() {
                self.slots[free_idx] = Some(node);
                free_idx
            } else {
                self.slots.push(Some(node));
                self.slots.len() - 1
            };
            self.index.insert(key, idx);
            self.len += 1;
            self.total_bytes = self.total_bytes.saturating_add(bytes);
            self.push_tail(idx);
        }
        // If an updated entry pushed total_bytes over max_bytes, trim older entries.
        while self.max_bytes > 0 && self.len > 1 && self.total_bytes > self.max_bytes {
            if self.pop_head().is_some() {
                self.evictions += 1;
            } else {
                break;
            }
        }
    }
}

/// Shared per-ticket scratch caches used during `SpeculativeLocal` preloading
/// so background loads (and ALL of their `session::par_map` helper threads on
/// 16–32 core CPUs, H1) read global LRUs via `peek()` (non-reordering) and
/// never insert into or evict active-area entries from global caches.
///
/// When a `WarmScene` is actually consumed by a real `P0Critical` transition,
/// [`promote_speculative_scratch`] merges these decoded entries into the global
/// caches so revisits and runtime spawns get instant cache hits (M6).
#[derive(Default)]
pub(crate) struct SpeculativeScratch {
    parsed_models: HashMap<ModelFileKey, (Arc<Model>, usize)>,
    model_irs: HashMap<ModelFileKey, Arc<ModelIr>>,
    model_fx: HashMap<ModelFxKey, Arc<ModelFx>>,
    textures: HashMap<TextureKey, Arc<TextureIr>>,
    companion_textures: HashMap<TextureKey, Arc<TextureIr>>,
    texture_bytes: usize,
    texture_budget_bytes: usize,
}

impl SpeculativeScratch {
    fn with_texture_budget(texture_budget_bytes: usize) -> Self {
        Self {
            texture_budget_bytes,
            ..Self::default()
        }
    }

    fn insert_texture(&mut self, key: TextureKey, tex: Arc<TextureIr>) {
        if self.textures.contains_key(&key) {
            return;
        }
        let bytes = texture_byte_size(&tex);
        if self.texture_bytes.saturating_add(bytes) <= self.texture_budget_bytes {
            self.texture_bytes = self.texture_bytes.saturating_add(bytes);
            self.textures.insert(key, tex);
        }
    }

    fn insert_companion_texture(&mut self, key: TextureKey, tex: Arc<TextureIr>) {
        if self.companion_textures.contains_key(&key) {
            return;
        }
        let bytes = texture_byte_size(&tex);
        if self.texture_bytes.saturating_add(bytes) <= self.texture_budget_bytes {
            self.texture_bytes = self.texture_bytes.saturating_add(bytes);
            self.companion_textures.insert(key, tex);
        }
    }

    /// Releases cached decoded textures once Stage 2 finishes building
    /// `LoadedScene` so a parked `WarmScene` never holds a duplicate copy of
    /// every scene texture for up to 30 s (N6).
    pub(crate) fn drop_textures(&mut self) {
        self.textures.clear();
        self.textures.shrink_to_fit();
        self.companion_textures.clear();
        self.companion_textures.shrink_to_fit();
        self.texture_bytes = 0;
    }

    #[cfg(feature = "probes")]
    pub(crate) fn texture_bytes(&self) -> usize {
        self.texture_bytes
    }
}

/// Counts any global viewer-cache insert that occurred while speculative mode
/// was active (invariant: always 0; checked by the H1 multi-worker spike).
static GLOBAL_INSERTS_WHILE_SPECULATIVE: AtomicU64 = AtomicU64::new(0);

pub fn global_inserts_while_speculative() -> u64 {
    GLOBAL_INSERTS_WHILE_SPECULATIVE.load(Ordering::Relaxed)
}

/// Enters `SpeculativeLocal` cache mode on the current `TaskBudget`, returning
/// `(guard, scratch)` so every scoped `par_map` helper thread automatically
/// inherits `scratch` (H1) and the caller can attach `scratch` to `WarmScene`
/// for M6 promotion on consumption.
pub(crate) fn enter_speculative_cache() -> (
    rules::task_budget::BudgetGuard,
    Arc<Mutex<SpeculativeScratch>>,
) {
    // N6: Cap in-flight scratch texture bytes to half the texture LRU budget
    // so even 4K-modded areas never balloon RAM during Stage 2.
    let budget = (crate::hardware_budget::HardwareBudget::current().texture_lru_bytes / 2)
        .max(64 * 1024 * 1024);
    let scratch = Arc::new(Mutex::new(SpeculativeScratch::with_texture_budget(budget)));
    let guard = rules::task_budget::enter_speculative_scratch(
        Arc::clone(&scratch) as Arc<dyn std::any::Any + Send + Sync>
    );
    (guard, scratch)
}

fn current_speculative_scratch() -> Option<Arc<Mutex<SpeculativeScratch>>> {
    rules::task_budget::speculative_scratch::<Mutex<SpeculativeScratch>>()
}

fn is_speculative_cache_active() -> bool {
    rules::task_budget::is_speculative()
}

/// Merges a consumed `WarmScene`'s scratch entries into the process-wide LRU
/// caches so revisits and runtime `CreateObject` spawns hit cache (M6).
pub(crate) fn promote_speculative_scratch(scratch: &Mutex<SpeculativeScratch>) {
    let taken = {
        let mut guard = scratch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *guard)
    };
    if !taken.parsed_models.is_empty()
        && let Ok(mut cache) = PARSED_MODELS.lock()
    {
        for (k, (v, bytes)) in taken.parsed_models {
            cache.insert(k, v, bytes);
        }
    }
    if !taken.model_irs.is_empty()
        && let Ok(mut cache) = MODEL_IRS.lock()
    {
        for (k, v) in taken.model_irs {
            let bytes = model_ir_byte_size(&v);
            cache.insert(k, v, bytes);
        }
    }
    if !taken.model_fx.is_empty()
        && let Ok(mut cache) = MODEL_FX.lock()
    {
        for (k, v) in taken.model_fx {
            let bytes = model_fx_byte_size(&v);
            cache.insert(k, v, bytes);
        }
    }
    if !taken.textures.is_empty()
        && let Ok(mut cache) = TEXTURES.lock()
    {
        for (k, v) in taken.textures {
            let bytes = texture_byte_size(&v);
            cache.insert(k, v, bytes);
        }
    }
    if !taken.companion_textures.is_empty()
        && let Ok(mut cache) = COMPANION_TEXTURES.lock()
    {
        for (k, v) in taken.companion_textures {
            let bytes = texture_byte_size(&v);
            cache.insert(k, v, bytes);
        }
    }
}

/// Monotonic counter incremented on every `forget` / `forget_all` call so
/// preloaded `SceneInputs` detect Studio/hot-reload invalidation immediately.
static FORGET_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn forget_generation() -> u64 {
    FORGET_GENERATION.load(Ordering::Acquire)
}

static PARSED_MODELS: LazyLock<Mutex<LruCache<ModelFileKey, Arc<Model>>>> = LazyLock::new(|| {
    let cap = crate::hardware_budget::HardwareBudget::current().parsed_models_bytes;
    Mutex::new(LruCache::new(96, cap))
});
static MODEL_IRS: LazyLock<Mutex<LruCache<ModelFileKey, Arc<ModelIr>>>> = LazyLock::new(|| {
    let cap = crate::hardware_budget::HardwareBudget::current().model_irs_bytes;
    Mutex::new(LruCache::new(512, cap))
});
static MODEL_FX: LazyLock<Mutex<LruCache<ModelFxKey, Arc<ModelFx>>>> = LazyLock::new(|| {
    let cap = crate::hardware_budget::HardwareBudget::current().model_fx_bytes;
    Mutex::new(LruCache::new(256, cap))
});
static TEXTURES: LazyLock<Mutex<LruCache<TextureKey, Arc<TextureIr>>>> = LazyLock::new(|| {
    let cap = crate::hardware_budget::HardwareBudget::current().texture_lru_bytes;
    Mutex::new(LruCache::new(1024, cap))
});
static COMPANION_TEXTURES: LazyLock<Mutex<LruCache<TextureKey, Arc<TextureIr>>>> =
    LazyLock::new(|| {
        let cap = crate::hardware_budget::HardwareBudget::current().companion_texture_lru_bytes;
        Mutex::new(LruCache::new(1024, cap))
    });

/// Returns live byte, entry, hit/miss and eviction statistics across all
/// global viewer LRU caches.
pub fn cache_stats() -> ViewerCacheStats {
    fn read<K: Eq + Hash + Clone, V>(lock: &Mutex<LruCache<K, V>>) -> LruStats {
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stats()
    }
    ViewerCacheStats {
        parsed_models: read(&PARSED_MODELS),
        model_irs: read(&MODEL_IRS),
        model_fx: read(&MODEL_FX),
        textures: read(&TEXTURES),
        companion_textures: read(&COMPANION_TEXTURES),
    }
}

fn same_disk_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .replace('/', "\\")
            .eq_ignore_ascii_case(&b.to_string_lossy().replace('/', "\\"))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn key_matches_any(key: &LocationKey, paths: &[std::path::PathBuf]) -> bool {
    paths.iter().any(|p| same_disk_path(&key.0, p))
}

fn pair_matches_any(
    (primary, secondary): &(LocationKey, Option<LocationKey>),
    paths: &[std::path::PathBuf],
) -> bool {
    key_matches_any(primary, paths)
        || secondary
            .as_ref()
            .is_some_and(|s| key_matches_any(s, paths))
}

/// Evicts any cached models, model IRs, model effects, textures, and companion
/// maps backed by any file in `paths`. Called by Studio's live asset watcher so
/// same-size or same-tick overwrites immediately reload fresh bytes.
pub fn forget(paths: &[std::path::PathBuf]) {
    if paths.is_empty() {
        return;
    }
    FORGET_GENERATION.fetch_add(1, Ordering::Release);
    let mut normalized: Vec<std::path::PathBuf> = Vec::with_capacity(paths.len() * 2);
    for path in paths {
        normalized.push(path.clone());
        if let Ok(canon) = std::fs::canonicalize(path) {
            normalized.push(canon);
        }
    }
    if let Ok(mut cache) = PARSED_MODELS.lock() {
        cache.retain_keys(|k| !pair_matches_any(k, &normalized));
    }
    let mut evicted_ids = Vec::new();
    if let Ok(mut cache) = MODEL_IRS.lock() {
        for (k, ir, _) in cache.iter() {
            if pair_matches_any(k, &normalized) && ir.id != 0 {
                evicted_ids.push(ir.id);
            }
        }
        cache.retain_keys(|k| !pair_matches_any(k, &normalized));
    }
    if let Ok(mut cache) = MODEL_FX.lock() {
        cache.retain_keys(|(self_key, parents)| {
            !pair_matches_any(self_key, &normalized)
                && !parents
                    .iter()
                    .flatten()
                    .any(|p| pair_matches_any(p, &normalized))
        });
    }
    if let Ok(mut cache) = TEXTURES.lock() {
        cache.retain_keys(|k| !pair_matches_any(k, &normalized));
    }
    if let Ok(mut cache) = COMPANION_TEXTURES.lock() {
        cache.retain_keys(|k| !pair_matches_any(k, &normalized));
    }
    if !evicted_ids.is_empty() {
        if let Ok(mut cache) = MODEL_CLIPS.lock()
            && let Some(lru) = cache.as_mut()
        {
            lru.retain_keys(|id| !evicted_ids.contains(id));
        }
        if let Ok(mut cache) = UNSAFE_RIGID_CACHE.lock()
            && let Some(lru) = cache.as_mut()
        {
            lru.retain_keys(|(target, parent)| {
                !evicted_ids.contains(target) && !evicted_ids.contains(parent)
            });
        }
        if let Ok(mut cache) = RIGID_REST_TURNS_CACHE.lock()
            && let Some(lru) = cache.as_mut()
        {
            lru.retain_keys(|(target, parent)| {
                !evicted_ids.contains(target) && !evicted_ids.contains(parent)
            });
        }
    }
}

/// Clears all process-wide viewer asset caches.
pub fn forget_all() {
    FORGET_GENERATION.fetch_add(1, Ordering::Release);
    if let Ok(mut cache) = PARSED_MODELS.lock() {
        cache.clear();
    }
    if let Ok(mut cache) = MODEL_IRS.lock() {
        cache.clear();
    }
    if let Ok(mut cache) = MODEL_FX.lock() {
        cache.clear();
    }
    if let Ok(mut cache) = TEXTURES.lock() {
        cache.clear();
    }
    if let Ok(mut cache) = COMPANION_TEXTURES.lock() {
        cache.clear();
    }
    if let Ok(mut cache) = MODEL_CLIPS.lock()
        && let Some(lru) = cache.as_mut()
    {
        lru.clear();
    }
    if let Ok(mut cache) = UNSAFE_RIGID_CACHE.lock()
        && let Some(lru) = cache.as_mut()
    {
        lru.clear();
    }
    if let Ok(mut cache) = RIGID_REST_TURNS_CACHE.lock()
        && let Some(lru) = cache.as_mut()
    {
        lru.clear();
    }
}

/// Approximate heap byte footprint of `tex`'s decoded pixel buffers.
pub fn texture_byte_size(tex: &TextureIr) -> usize {
    tex.mips.iter().map(Vec::len).sum::<usize>()
        + tex.faces.iter().flatten().map(Vec::len).sum::<usize>()
        + tex.frame_mips.iter().flatten().map(Vec::len).sum::<usize>()
}

/// Drops CPU pixel buffers from `tex` while keeping `tex.facts` (blending,
/// dimensions, tuning) intact for post-spawn metadata queries such as door
/// glow classification (`model_fx::glows`).
pub fn strip_texture_pixels(tex: &mut TextureIr) {
    drop(take_texture_pixels(tex));
}

/// `strip_texture_pixels` that leaves it to the caller where the pixels are
/// dropped. An area has hundreds of megabytes of them.
pub fn take_texture_pixels(tex: &mut TextureIr) -> impl Send + use<> {
    (
        std::mem::take(&mut tex.mips),
        std::mem::take(&mut tex.faces),
        std::mem::take(&mut tex.frame_mips),
    )
}

/// Approximate heap byte footprint of a [`MeshIr`] for LRU budgeting.
pub(crate) fn mesh_byte_size(mesh: &MeshIr) -> usize {
    mesh.positions.len() * 12
        + mesh.normals.len() * 12
        + mesh.uv1.len() * 8
        + mesh.uv2.len() * 8
        + mesh.indices.len() * 4
        + 256
}

/// Approximate heap byte footprint of a [`ModelIr`] for LRU budgeting.
fn model_ir_byte_size(ir: &ModelIr) -> usize {
    let mesh_bytes: usize = ir.meshes.iter().chain(&ir.folded).map(mesh_byte_size).sum();
    let anim_bytes: usize = ir
        .animations
        .iter()
        .map(|a| {
            let tracks: usize = a
                .tracks
                .iter()
                .map(|t| t.positions.len() * 16 + t.orientations.len() * 20 + 64)
                .sum();
            tracks + a.settings.len() * 64 + a.events.len() * 32 + 128
        })
        .sum();
    mesh_bytes + ir.nodes.len() * 160 + anim_bytes + 512
}

/// Approximate heap byte footprint of a [`ModelFx`] for LRU budgeting.
fn model_fx_byte_size(fx: &ModelFx) -> usize {
    let surfaces: usize = fx.surfaces.values().map(|m| m.len() * 128 + 64).sum();
    let lights: usize = fx.lights.values().map(|m| m.len() * 128 + 64).sum();
    surfaces + lights + fx.emitters.len() * 512 + 256
}

/// The session crate's parallel map, which keeps the results in order.
pub(crate) use session::par_map;

pub fn texture(resolver: &Resolver, name: &str) -> Option<TextureIr> {
    texture_arc(resolver, name).map(|arc| (*arc).clone())
}

/// Loads a texture and returns its physical VFS cache key alongside it so
/// callers can record `TextureProvenance` without re-probing the VFS (`M3`).
fn texture_with_key(resolver: &Resolver, name: &str) -> Option<(TextureIr, Option<TextureKey>)> {
    let (arc, key) = texture_arc_with_key(resolver, name)?;
    Some(((*arc).clone(), key))
}

/// The texture `name` when it is still in the decoded texture cache, with the
/// cache key it was found under. It never reads the disk, so the main thread
/// can call it in the middle of play.
pub fn cached_texture(resolver: &Resolver, name: &str) -> Option<(Arc<TextureIr>, TextureKey)> {
    let key = resolver.texture_cache_key(name)?;
    let hit = TEXTURES.lock().ok()?.peek(&key).cloned()?;
    Some((hit, key))
}

/// Zero-copy cached texture lookup returning `Arc<TextureIr>`.
pub fn texture_arc(resolver: &Resolver, name: &str) -> Option<Arc<TextureIr>> {
    texture_arc_with_key(resolver, name).map(|(arc, _)| arc)
}

/// Decodes the texture `name` like [`texture_arc`], and returns the files it
/// came from. It reads the disk when the decoded texture cache does not have
/// the texture, so only a background thread should call it.
pub fn decoded_texture(resolver: &Resolver, name: &str) -> Option<(Arc<TextureIr>, TextureKey)> {
    let (texture, key) = texture_arc_with_key(resolver, name)?;
    Some((texture, key?))
}

fn texture_arc_with_key(
    resolver: &Resolver,
    name: &str,
) -> Option<(Arc<TextureIr>, Option<TextureKey>)> {
    let key = resolver.texture_cache_key(name);
    let scratch = current_speculative_scratch();
    if let Some(key) = key.as_ref() {
        if let Some(scratch) = scratch.as_ref() {
            let local_hit = scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .textures
                .get(key)
                .cloned();
            if let Some(hit) = local_hit {
                return Some((hit, Some(key.clone())));
            }
            if let Ok(cache) = TEXTURES.lock()
                && let Some(hit) = cache.peek(key)
            {
                return Some((Arc::clone(hit), Some(key.clone())));
            }
        } else if let Ok(mut cache) = TEXTURES.lock()
            && let Some(hit) = cache.get(key)
        {
            return Some((Arc::clone(hit), Some(key.clone())));
        }
    }
    let parsed = resolver.read_texture(name)?;
    let decoded = (parsed.as_ref().ok()).and_then(|texture| {
        let txi = texture_txi(Some(texture), |restype| resolver.read(name, restype));
        TextureIr::from_texture(texture, txi.as_ref())
    });
    if decoded.is_none() {
        static WARNED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
        let mut warned = WARNED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if warned.insert(name.to_string()) {
            let why = parsed
                .err()
                .unwrap_or_else(|| "a level does not decode".into());
            warn!("texture {name} does not read, drawn as missing: {why}");
        }
    }
    let fitted =
        (decoded.as_ref()).and_then(|texture| crate::scene::fit_to_gpu(texture, Some(name)));
    let result = fitted.or(decoded)?;
    let arc = Arc::new(result);
    if let Some(key_ref) = key.as_ref()
        && !rules::task_budget::is_tainted_or_cancelled()
    {
        if let Some(scratch) = scratch.as_ref() {
            scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert_texture(key_ref.clone(), Arc::clone(&arc));
        } else {
            if is_speculative_cache_active() {
                GLOBAL_INSERTS_WHILE_SPECULATIVE.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut cache) = TEXTURES.lock() {
                let bytes = texture_byte_size(&arc);
                cache.insert(key_ref.clone(), Arc::clone(&arc), bytes);
            }
        }
    }
    Some((arc, key))
}

/// A companion map of a texture pack, read and decoded by its whole name
/// (`Resolver::read_mod_only_texture`), with the numbers its TXI sets to
/// tune the texture it belongs to (`material_maps::tuning_of`). Cached in
/// `COMPANION_TEXTURES` keyed by `(path, offset, size, mtime)` so unchanged
/// 4K `_n`/`_rm`/`_h`/`_g` maps never re-decode across hot-reloads.
///
/// The fast decode does not look at the alpha, so `alpha` says whether the
/// caller goes by `TextureFacts::alpha`.
pub fn companion_texture(
    resolver: &Resolver,
    name: &str,
    alpha: CompanionAlpha,
) -> Option<TextureIr> {
    let mut map = (*companion_texture_arc(resolver, name, None)?).clone();
    if alpha == CompanionAlpha::Judged {
        map.facts.alpha = crate::material_maps::has_alpha(&map);
    }
    Some(map)
}

/// What the caller of `companion_texture` needs to know of the map's alpha.
/// The map keeps its alpha channel either way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompanionAlpha {
    /// `TextureFacts::alpha` says whether some texel's alpha is under 1.
    Judged,
    /// `TextureFacts::alpha` is false, whatever the map holds.
    Unread,
}

/// Zero-copy cached companion texture lookup returning `Arc<TextureIr>`.
/// Its `TextureFacts::alpha` is false, whatever the map holds.
/// When `settle_key` is provided (e.g. `foo.kjk_rm`), `_rm` cavity settlement
/// runs once before caching so subsequent lookups and Tier-1 swaps incur zero
/// copies and zero full-texture scans.
pub fn companion_texture_arc(
    resolver: &Resolver,
    name: &str,
    settle_key: Option<&str>,
) -> Option<Arc<TextureIr>> {
    let key = resolver.mod_only_texture_cache_key(name);
    let scratch = current_speculative_scratch();
    if let Some(key) = key.as_ref() {
        if let Some(scratch) = scratch.as_ref() {
            let local_hit = scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .companion_textures
                .get(key)
                .cloned();
            if let Some(hit) = local_hit {
                return Some(hit);
            }
            if let Ok(cache) = COMPANION_TEXTURES.lock()
                && let Some(hit) = cache.peek(key)
            {
                return Some(Arc::clone(hit));
            }
        } else if let Ok(mut cache) = COMPANION_TEXTURES.lock()
            && let Some(hit) = cache.get(key)
        {
            return Some(Arc::clone(hit));
        }
    }
    let (texture, txi) = match resolver.read_mod_only_texture(name)? {
        Ok(read) => read,
        Err(why) => {
            warn!("companion map {name} does not read: {why}");
            return None;
        }
    };
    let Some(decoded) = TextureIr::from_companion_texture(&texture, txi.as_ref()) else {
        warn!("companion map {name} does not decode");
        return None;
    };
    // The file's own pixels, which are hundreds of megabytes for the largest
    // maps, are not held while the texture is fitted.
    drop(texture);
    let mut fitted = crate::scene::fit_to_gpu(&decoded, Some(name)).unwrap_or(decoded);
    if let Some(txi) = &txi {
        fitted.facts.tuning = crate::material_maps::tuning_of(txi);
    }
    if let Some(skey) = settle_key {
        crate::material_maps::settle_rm_map(skey, &mut fitted);
    }
    let arc = Arc::new(fitted);
    if let Some(key) = key
        && !rules::task_budget::is_tainted_or_cancelled()
    {
        if let Some(scratch) = scratch.as_ref() {
            scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert_companion_texture(key, Arc::clone(&arc));
        } else {
            if is_speculative_cache_active() {
                GLOBAL_INSERTS_WHILE_SPECULATIVE.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut cache) = COMPANION_TEXTURES.lock() {
                let bytes = texture_byte_size(&arc);
                cache.insert(key, Arc::clone(&arc), bytes);
            }
        }
    }
    Some(arc)
}

impl LoadedScene {
    /// Whether the area's bake takes no ray-traced direct light under "auto".
    /// A bake that leaves the suns' direct light out does, unless its sun has a
    /// stencil: such a room looks the same at every shadow setting.
    pub fn bake_untraced(&self) -> bool {
        self.baked && (!self.indirect_bake || self.sky.stencil().is_some())
    }

    /// The lightmap the game's data stores under `name`: the one a baked
    /// lightmap is drawn in the place of (`stored_lightmaps`), or the one
    /// the area draws.
    pub fn stored_lightmap(&self, name: &str) -> Option<&TextureIr> {
        if self.unlit_lightmaps.contains(&name.to_ascii_lowercase()) {
            return None;
        }
        stored_or_drawn(&self.stored_lightmaps, &self.textures, name)
    }

    /// Merges textures from a model spawned during play (`made`, `wardrobe`)
    /// into `self.textures` as metadata shells, stripping CPU pixel buffers
    /// unless a particle emitter in `self.own_fx` needs live pixels. Replaces
    /// a previously stripped entry if an emitter now requires live pixels.
    pub fn retain_runtime_textures(&mut self, textures: BTreeMap<String, TextureIr>) {
        let fx_keep: BTreeSet<String> = self
            .own_fx
            .iter()
            .flat_map(|own| crate::model_fx::texture_names((&own.fx, &own.chunks)))
            .cloned()
            .collect();
        for (name, mut texture) in textures {
            let keep = fx_keep.contains(name.as_str());
            if !keep {
                strip_texture_pixels(&mut texture);
            }
            match self.textures.entry(name) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(texture);
                }
                std::collections::btree_map::Entry::Occupied(mut slot)
                    if keep && !slot.get().has_pixels() =>
                {
                    slot.insert(texture);
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
            }
        }
    }

    /// Borrowing counterpart to [`Self::retain_runtime_textures`] for callers
    /// that still need the live-pixel map afterwards (`wardrobe`): inserts
    /// [`TextureIr::metadata_shell`] without cloning pixel buffers unless an
    /// `own_fx` emitter needs them.
    pub fn retain_runtime_textures_ref(&mut self, textures: &BTreeMap<String, TextureIr>) {
        let fx_keep: BTreeSet<String> = self
            .own_fx
            .iter()
            .flat_map(|own| crate::model_fx::texture_names((&own.fx, &own.chunks)))
            .cloned()
            .collect();
        for (name, texture) in textures {
            let keep = fx_keep.contains(name.as_str());
            match self.textures.entry(name.clone()) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(if keep {
                        texture.clone()
                    } else {
                        texture.metadata_shell()
                    });
                }
                std::collections::btree_map::Entry::Occupied(mut slot)
                    if keep && !slot.get().has_pixels() =>
                {
                    slot.insert(texture.clone());
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
            }
        }
    }
}

/// The lightmap the game's data stores under `name`: from `stored`, the
/// stored lightmaps a baked one is drawn in the place of, by name in lower
/// case, else from `drawn`, the area's textures.
pub fn stored_or_drawn<'a>(
    stored: &'a BTreeMap<String, TextureIr>,
    drawn: &'a BTreeMap<String, TextureIr>,
    name: &str,
) -> Option<&'a TextureIr> {
    stored
        .get(&name.to_ascii_lowercase())
        .or_else(|| drawn.get(name))
}

/// The lines `<lightmap> <number>` of file `file` in `source`, by the
/// lightmap's name in lower case.
fn baked_numbers(source: &crate::level_data::BakeSource, file: &str) -> BTreeMap<String, f32> {
    let Some(text) = source.read_text(file) else {
        return BTreeMap::new();
    };
    (text.lines())
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let (name, fill) = line.split_once(' ')?;
            Some((name.to_ascii_lowercase(), fill.trim().parse().ok()?))
        })
        .collect()
}

/// Key suffix used in `textures` for companion directional GI lightmaps
/// loaded alongside a baked `.klm` or `.png` (`<name>.dir.png`).
pub const DIR_LIGHTMAP_SUFFIX: &str = ".kjk_dir";

/// One bake source (folder or packed mod archive prefix), indexed once.
#[derive(Clone, Debug)]
struct BakeFolder {
    source: crate::level_data::BakeSource,
    /// Its baked lightmaps, by lowercase stem -> file name in `source`.
    lightmaps: BTreeMap<String, String>,
    /// Optional baked directional GI lightmaps (`<name>.dir.png`), by lowercase
    /// stem -> file name in `source`.
    dir_lightmaps: BTreeMap<String, String>,
    /// How much of its stored light each baked lightmap takes: `fill.txt`,
    /// which `kjk detail-bake --fill-stored` writes.
    fills: BTreeMap<String, f32>,
    /// The least share of its stored linear light each texel of a baked
    /// lightmap shows: `floor.txt`. The bake writes it for a module with the
    /// stored fill, so a wall that no lamp reaches is not black (`FILL_FLOOR`
    /// in `crates/kjk/src/detail_bake/gpu.rs`).
    floors: BTreeMap<String, f32>,
    /// Whether the bake asks for its rooms' surfaces with no lightmap to be
    /// dark (`unlit.txt`, `dark_unlit`).
    unlit: bool,
    /// Whether the set's lightmaps leave out the suns' direct light
    /// (`indirect.txt`, `indirect_bake`).
    indirect: bool,
    /// The lightmaps the set shows from the player's own stored lightmaps
    /// at their stored light, by name in lower case
    /// (`stored_fill::STORED_FILE`). It holds no PNG of them.
    stored: BTreeSet<String>,
    /// Its fingerprint (`bake_fingerprint::FILE`). `None` for a set baked
    /// before the baker wrote one, which the game shows as it is. The reason
    /// for a file that does not read, and the game then shows none of it.
    stamp: Option<Result<crate::bake_fingerprint::Fingerprint, String>>,
    /// The parts of its light, for a bake that holds them apart
    /// (`split_light`). Its lightmaps are then the sums of its sets'.
    split: Option<Split>,
}

/// A bake's sets and how much of each its light takes now.
#[derive(Clone, Debug)]
struct Split {
    index: Arc<crate::split_light::Index>,
    shares: Vec<crate::split_light::Share>,
}

impl Split {
    /// The sets in `source`, for the light they were made for.
    fn read(source: &crate::level_data::BakeSource) -> Option<Split> {
        use crate::split_light::{FOLDER, INDEX, Index};
        let text = source.inside(FOLDER).read_text(INDEX)?;
        match Index::parse(&text) {
            Ok(index) => Some(Split {
                shares: index.shares(&index.made_for()),
                index: Arc::new(index),
            }),
            Err(why) => {
                warn!("{}/{FOLDER}/{INDEX}: {why}, so the game takes no light from its sets", source.label());
                None
            }
        }
    }

    /// Where the set of `share` is.
    fn set(
        &self,
        source: &crate::level_data::BakeSource,
        share: &crate::split_light::Share,
    ) -> crate::level_data::BakeSource {
        source.inside(crate::split_light::FOLDER).inside(&self.index.sets[share.set].name)
    }
}

impl BakeFolder {
    /// This folder with its light added up for `light`. A bake that is not
    /// split stays as it is.
    fn lit_for(self: &Arc<Self>, light: Option<&crate::sky_now::BakedLight>) -> Arc<BakeFolder> {
        let (Some(split), Some(light)) = (&self.split, light) else {
            return Arc::clone(self);
        };
        Arc::new(BakeFolder {
            split: Some(Split {
                index: Arc::clone(&split.index),
                shares: split.index.shares(light),
            }),
            ..BakeFolder::clone(self)
        })
    }

    /// The linear lightmap `file` and its direction map.
    fn klm(&self, file: &str) -> Option<(TextureIr, Option<TextureIr>)> {
        let Some(split) = &self.split else {
            let klm = asset_odyssey::lightmap::decode_klm(&self.source.read(file)?)?;
            let stem = file.strip_suffix(".klm")?;
            let ways = (self.dir_lightmaps.get(stem))
                .and_then(|file| load_dir_lightmap(&self.source, file));
            return Some((klm, ways));
        };
        let mut sum = crate::split_light::Sum::default();
        for share in &split.shares {
            let set = split.set(&self.source, share);
            let added = add_lightmap(&mut sum, share, &set, file);
            if let Err(why) = added {
                warn!("{}/{file}: {why}", set.label());
                return None;
            }
        }
        sum.finish()
    }

    /// The hybrid light probes.
    fn hybrid_probes(&self) -> Option<asset_odyssey::lightmap::HybridProbeSet> {
        use asset_odyssey::lightmap::decode_hybrid_probes;
        let file = crate::light_probes::HYBRID_BIN_FILE;
        let Some(split) = &self.split else {
            return decode_hybrid_probes(&self.source.read(file)?);
        };
        let sets = (split.shares.iter())
            .map(|share| {
                let bytes = split.set(&self.source, share).read(file)?;
                Some((*share, decode_hybrid_probes(&bytes)?))
            })
            .collect::<Option<Vec<_>>>();
        let sum = sets
            .ok_or_else(|| "a set has none that read".to_string())
            .and_then(crate::split_light::add_probes);
        (sum.inspect_err(|why| warn!("{}: no light probes, because {why}", self.source.label()))).ok()
    }

    /// The light on the placeables' vertices (`placeable_light::read_text`).
    fn placeables(
        &self,
        area: &str,
        names: &BTreeMap<u32, &str>,
        fill: &mut crate::placeable_light::AddFill<'_>,
    ) -> BTreeMap<u32, crate::placeable_light::BakedPlaceable> {
        let file = crate::placeable_light::FILE;
        let mut read = |source: &crate::level_data::BakeSource| {
            let text = source.read_text(file)?;
            let label = format!("{}/{file}", source.label());
            Some(crate::placeable_light::read_text(&text, &label, area, names, fill))
        };
        let Some(split) = &self.split else {
            return read(&self.source).unwrap_or(BTreeMap::new());
        };
        let sets = (split.shares.iter())
            .filter_map(|share| Some((*share, read(&split.set(&self.source, share))?)))
            .collect();
        crate::split_light::add_placeables(sets)
    }
}

/// Adds the lightmap `file` of the set in `set` to `sum`.
fn add_lightmap(
    sum: &mut crate::split_light::Sum,
    share: &crate::split_light::Share,
    set: &crate::level_data::BakeSource,
    file: &str,
) -> Result<(), String> {
    use asset_odyssey::lightmap::{decode_dir_pixel, decode_klm_level0, f16_to_f32};
    use crate::split_light::Texels;
    let bytes = set.read(file).ok_or("it is missing")?;
    let (width, height, texels) = decode_klm_level0(&bytes).ok_or("it does not read")?;
    let texels = texels.as_chunks::<8>().0;
    let light = Texels {
        width: width as usize,
        height: height as usize,
        at: |i: usize| {
            let [a, b, c, d, e, f, g, h] = texels[i];
            [[a, b], [c, d], [e, f], [g, h]].map(|part| f16_to_f32(u16::from_le_bytes(part)))
        },
    };
    let stem = file.strip_suffix(".klm").unwrap_or(file);
    let map = load_dir_lightmap(set, &format!("{stem}.dir.png"));
    let ways = map.as_ref().map(|map| {
        let pixels = map.mips[0].as_chunks::<4>().0;
        Texels {
            width: map.width as usize,
            height: map.height as usize,
            at: |i: usize| {
                let ([x, y, z], strength) = decode_dir_pixel(pixels[i]);
                [x, y, z, strength]
            },
        }
    });
    sum.add(share, &light, ways.as_ref())
}

/// The installed download's area folder paths (`lighting_bakes::folders`), listed
/// lazily without reading every area's files on first load.
static DOWNLOAD_PATHS: std::sync::LazyLock<Vec<std::path::PathBuf>> =
    std::sync::LazyLock::new(|| {
        let paths = crate::lighting_bakes::folders();
        if !paths.is_empty() {
            bevy::log::info!(
                "the baked lightmaps of the lighting download: {} areas",
                paths.len()
            );
        }
        paths
    });

/// The folders that `KJK_DETAIL_BAKES` names (`variable_folders`).
static VARIABLE_PATHS: std::sync::LazyLock<Vec<std::path::PathBuf>> =
    std::sync::LazyLock::new(variable_folders);

/// Loaded official download `BakeFolder` entries keyed by their index in
/// `DOWNLOAD_PATHS`.
static LOADED_DOWNLOAD_FOLDERS: std::sync::Mutex<BTreeMap<usize, Option<Arc<BakeFolder>>>> =
    std::sync::Mutex::new(BTreeMap::new());

/// Indexes one `BakeSource` (folder on disk or packed `.kjkmod` archive prefix)
/// without writing any file to disk.
fn load_bake_source(source: crate::level_data::BakeSource) -> Option<Arc<BakeFolder>> {
    let folder = read_bake_source(source)?;
    let label = folder.source.label();
    match &folder.stamp {
        None => warn!(
            "the bake in {label} has no {}, so the game cannot check that it was made from the game's files, and shows it as it is",
            crate::bake_fingerprint::FILE
        ),
        Some(Err(why)) => warn!("{why}, so the game shows none of the bake in {label}"),
        Some(Ok(_)) => {}
    }
    Some(folder)
}

fn read_bake_source(source: crate::level_data::BakeSource) -> Option<Arc<BakeFolder>> {
    if let Some(dir) = source.dir_path()
        && !dir.is_dir()
    {
        warn!("no folder of baked lightmaps at {}", dir.display());
        return None;
    }
    let split = Split::read(&source);
    // Every set holds the same lightmaps.
    let files = match split.as_ref().and_then(|split| Some((split, split.shares.first()?))) {
        Some((split, share)) => split.set(&source, share).list_files(),
        None => source.list_files(),
    };
    let mut lightmaps = BTreeMap::new();
    let mut dir_lightmaps = BTreeMap::new();
    for name in files {
        if let Some(stem) = name
            .strip_suffix(".dir.png")
            .filter(|stem| !stem.is_empty())
        {
            dir_lightmaps.insert(stem.to_string(), name);
            continue;
        }
        if let Some(stem) = name.strip_suffix(".klm").filter(|stem| !stem.is_empty()) {
            lightmaps.insert(stem.to_string(), name);
        } else if let Some(stem) = name.strip_suffix(".png").filter(|stem| !stem.is_empty()) {
            lightmaps.entry(stem.to_string()).or_insert(name);
        }
    }
    let label = source.label();
    let stamp = source.read_text(crate::bake_fingerprint::FILE).map(|text| {
        crate::bake_fingerprint::parse(&text)
            .ok_or_else(|| format!("{label}/{} does not read", crate::bake_fingerprint::FILE))
    });
    let stored = source
        .read_text(crate::stored_fill::STORED_FILE)
        .map_or_else(BTreeSet::new, |text| {
            crate::stored_fill::stored_names_from_text(&text)
        });
    Some(Arc::new(BakeFolder {
        lightmaps,
        dir_lightmaps,
        fills: baked_numbers(&source, "fill.txt"),
        floors: baked_numbers(&source, "floor.txt"),
        unlit: source.has("unlit.txt"),
        // No set holds the suns' direct light.
        indirect: split.is_some() || source.has("indirect.txt"),
        stored,
        stamp,
        split,
        source,
    }))
}

/// Candidate bake sources for `(module, area)` ordered from lowest to highest
/// priority (because `chosen_bake` and lightmap lookups prefer the last
/// matching entry):
/// 1. Official lighting download when Enhanced Lightmaps is active and not
///    suppressed by D23 (`!classic && level_data.has_mod_lights(module)`)
/// 2. Latest active mod's bake (`level_data.bake(module)`) when not Classic
/// 3. Developer `KJK_BAKE_DIR` folders (`VARIABLE_PATHS`)
/// 4. Explicit `--bake <folder>` override (`bake_override`)
///
/// Collecting all applicable tiers allows an area that does not match
/// `--bake` (for example after transitioning to a different module) to fall
/// back cleanly to its mod bake or the official download.
fn candidate_bakes_for(
    module: &str,
    area: &str,
    level_data: &crate::level_data::LevelData,
    bake_override: Option<&std::path::Path>,
    lightmaps: bool,
    classic: bool,
) -> Vec<Arc<BakeFolder>> {
    let mut out = Vec::new();
    let suppress_official = !classic && level_data.has_mod_lights(module);
    let download =
        !classic && !suppress_official && lightmaps && crate::light_mode::baked_anywhere(lightmaps);
    if download {
        for (index, path) in DOWNLOAD_PATHS.iter().enumerate() {
            let matches_area = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(area));
            if !matches_area {
                continue;
            }
            let cached = LOADED_DOWNLOAD_FOLDERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&index)
                .cloned();
            let loaded = match cached {
                Some(entry) => entry,
                None => {
                    let fresh = load_bake_source(crate::level_data::BakeSource::Dir(path.clone()));
                    LOADED_DOWNLOAD_FOLDERS
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .entry(index)
                        .or_insert(fresh)
                        .clone()
                }
            };
            if let Some(folder) = loaded {
                out.push(folder);
            }
        }
    }
    if !classic
        && let Some(mod_bake) = level_data.bake(module)
        && let Some(folder) = load_bake_source(mod_bake.clone())
    {
        out.push(folder);
    }
    for var_path in VARIABLE_PATHS.iter() {
        if let Some(folder) = load_bake_source(crate::level_data::BakeSource::Dir(var_path.clone()))
        {
            out.push(folder);
        }
    }
    if let Some(path) = bake_override
        && let Some(folder) =
            load_bake_source(crate::level_data::BakeSource::Dir(path.to_path_buf()))
    {
        out.push(folder);
    }
    out
}

/// How much of a bake folder the game takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderUse {
    /// The lightmaps, their fills, the probes and the placeables' light.
    Whole,
    /// Everything but the placeables' light.
    Lightmaps,
    /// Nothing. The area is drawn as if no bake existed for it.
    Nothing,
}

/// A bake source that the game takes something of for an area.
#[derive(Debug, Clone)]
struct Used {
    folder: Arc<BakeFolder>,
    using: FolderUse,
    /// How the set fits the player's files, for a set with exact lines.
    fit: Option<Arc<crate::bake_fingerprint::Fit>>,
}

/// A stamped set's verdict over the player's files, and its fit when it has
/// exact lines.
#[derive(Debug, Clone)]
struct Judged {
    verdict: crate::bake_fingerprint::Verdict,
    fit: Option<crate::bake_fingerprint::Fit>,
}

/// Judges the set stamped `stamp` over the player's files `current`. A set
/// without exact lines is judged by `rooms` and `placeables` alone
/// (`bake_fingerprint::verdict`). A set with them is judged lightmap by
/// lightmap (`bake_fingerprint::fit`). It is refused when no baked lightmap
/// matches, and the area is then drawn with the game's own lighting. A set
/// that fits in full ranks as `Whole`. A set that fits in part ranks as
/// `LightmapsOnly`, but the game still takes the light of each placeable
/// that matches.
fn judge(
    stamp: &crate::bake_fingerprint::Fingerprint,
    current: &crate::bake_fingerprint::Current,
) -> Judged {
    use crate::bake_fingerprint::Verdict;
    match crate::bake_fingerprint::fit(stamp, current) {
        None => Judged {
            verdict: crate::bake_fingerprint::verdict(stamp, &current.print),
            fit: None,
        },
        Some(Err(why)) => Judged {
            verdict: Verdict::Refused(why),
            fit: None,
        },
        Some(Ok(fit)) if !fit.baked() => Judged {
            verdict: Verdict::Refused(
                "no baked lightmap is drawn on the room triangles the bake was made over".into(),
            ),
            fit: None,
        },
        Some(Ok(fit)) => Judged {
            verdict: if fit.differing.is_empty() && !fit.placeables_differ {
                Verdict::Whole
            } else {
                Verdict::LightmapsOnly
            },
            fit: Some(fit),
        },
    }
}

/// Whether the set in `folder` may have been made with the mods' rooms and
/// cannot say so: it was stamped before kjk listed the replaced rooms, or
/// without any. A mod's own bake, one given with `--bake` and one that
/// `KJK_DETAIL_BAKES` names count. A bake of the lighting download is never
/// made with a mod's rooms.
fn made_before_replaced_rooms(
    folder: &BakeFolder,
    stamp: &crate::bake_fingerprint::Fingerprint,
    current: &crate::bake_fingerprint::Current,
) -> bool {
    let lists_none = (stamp.exact.as_ref()).is_none_or(|exact| exact.replaced.is_empty());
    let downloaded = (folder.source.dir_path())
        .is_some_and(|dir| DOWNLOAD_PATHS.iter().any(|path| path == dir));
    lists_none
        && !downloaded
        && !current.replaced.is_empty()
        && stamp.rooms != current.print.rooms
}

/// Judges candidate bake sources against `resolver`'s files for `area` and
/// returns the accepted `Used` entries in list order.
fn resolve_used_bakes(
    resolver: &Resolver,
    (area, area_data): (&asset_odyssey::module::AreaIr, &crate::area_data::AreaData),
    candidates: Vec<Arc<BakeFolder>>,
) -> Vec<Used> {
    use crate::bake_fingerprint::Verdict;
    let stamped: Vec<(
        usize,
        Arc<BakeFolder>,
        &crate::bake_fingerprint::Fingerprint,
    )> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, folder)| match &folder.stamp {
            Some(Ok(stamp)) if stamp.area.eq_ignore_ascii_case(&area.resref) => {
                Some((index, Arc::clone(folder), stamp))
            }
            _ => None,
        })
        .collect();
    let mut decisions: BTreeMap<usize, (FolderUse, Option<Arc<crate::bake_fingerprint::Fit>>)> =
        BTreeMap::new();
    if !stamped.is_empty() {
        let name = area.resref.to_ascii_lowercase();
        let name = name.as_str();
        let drawn = std::cell::LazyCell::new(|| {
            let started = std::time::Instant::now();
            let current = crate::bake_fingerprint::current_drawn(resolver, area, area_data);
            bevy::log::info!(
                "{name}: the game's files have the fingerprint rooms {} placeables {} (computed in {:.0} ms)",
                current.print.rooms,
                current.print.placeables,
                started.elapsed().as_secs_f64() * 1000.0
            );
            current
        });
        // The game's files without the mods' rooms, for the bakes stamped
        // before kjk listed the replaced rooms.
        let plain = std::cell::OnceCell::new();
        let judged: Vec<(usize, Arc<BakeFolder>, Judged)> = (stamped.iter())
            .map(|(index, folder, stamp)| {
                if let Some(why) = crate::bake_fingerprint::other_format(stamp) {
                    let refused = Judged {
                        verdict: Verdict::Refused(why),
                        fit: None,
                    };
                    return (*index, Arc::clone(folder), refused);
                }
                let current = if made_before_replaced_rooms(folder, stamp, &drawn) {
                    bevy::log::info!(
                        "{name}: the bake in {} does not say which rooms the mods replaced in it, so the game takes it as made with the mods' rooms",
                        folder.source.label()
                    );
                    plain.get_or_init(|| crate::bake_fingerprint::current(resolver, area))
                } else {
                    &*drawn
                };
                (*index, Arc::clone(folder), judge(stamp, current))
            })
            .collect();
        let verdicts: Vec<(usize, Verdict)> = (judged.iter())
            .map(|(index, _, judged)| (*index, judged.verdict.clone()))
            .collect();
        let chosen = chosen_bake(&verdicts);
        for (index, folder, Judged { verdict, fit }) in judged {
            let label = folder.source.label();
            if let Some(fit) = fit.filter(|_| Some(index) == chosen) {
                report_fit(name, &label, &fit);
                decisions.insert(index, (FolderUse::Whole, Some(Arc::new(fit))));
                continue;
            }
            let using = match (&verdict, Some(index) == chosen) {
                (Verdict::Whole, true) => {
                    bevy::log::info!(
                        "{name}: the bake in {label} was made from the game's files, and the game shows all of it"
                    );
                    FolderUse::Whole
                }
                (Verdict::LightmapsOnly, true) => {
                    warn!(
                        "{name}: the bake in {label} was made with other placeables than the game's files have, so the game shows its lightmaps, and the placeables take their light from the light probes"
                    );
                    FolderUse::Lightmaps
                }
                (Verdict::Refused(why), _) => {
                    warn!(
                        "{name}: the game shows its own lightmaps and nothing of the bake in {label}, because {why}"
                    );
                    FolderUse::Nothing
                }
                (_, false) => {
                    bevy::log::info!(
                        "{name}: the bake in {label} is not used, because a folder later in the list or one that matches better holds a bake of this area"
                    );
                    FolderUse::Nothing
                }
            };
            decisions.insert(index, (using, None));
        }
    }
    candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, folder)| {
            let (using, fit) = match &folder.stamp {
                None => (FolderUse::Whole, None),
                Some(Err(_)) => return None,
                Some(Ok(_)) => decisions.get(&index)?.clone(),
            };
            (using != FolderUse::Nothing).then_some(Used { folder, using, fit })
        })
        .collect()
}

/// Says in the log how the chosen set in folder `path` fits the files of
/// area `area`: how many of its baked lightmaps match, each lightmap that
/// differs with the room models that draw it, and whether its placeables
/// differ.
fn report_fit(area: &str, path: &str, fit: &crate::bake_fingerprint::Fit) {
    let total = fit.matching.len() + fit.differing.len();
    bevy::log::info!(
        "{area}: the bake in {path} fits {} of its {total} baked lightmaps to the game's files, and the game shows those",
        fit.matching.len()
    );
    for (lightmap, rooms) in &fit.differing {
        let drawn_by = if rooms.is_empty() {
            "No room model draws it any more.".to_string()
        } else {
            format!(
                "These room models draw it: {}.",
                rooms.iter().cloned().collect::<Vec<_>>().join(", ")
            )
        };
        warn!(
            "{area}: the room triangles of lightmap {lightmap} differ from the ones the bake in {path} was made over, so the game draws it at its stored light. {drawn_by}"
        );
    }
    if fit.placeables_differ {
        warn!(
            "{area}: some lit placeables differ from the ones the bake in {path} was made with. {} of them match and take the bake's light, and the others take their light from the light probes",
            fit.placeables.len()
        );
    }
}

/// Of the folders stamped for one area, with each one's verdict in the
/// list's order, the one the game takes: the last that matches whole, else
/// the last whose lightmaps alone match. `None` when every one is refused.
fn chosen_bake(verdicts: &[(usize, crate::bake_fingerprint::Verdict)]) -> Option<usize> {
    use crate::bake_fingerprint::Verdict;
    let last = |wanted: Verdict| {
        (verdicts.iter().rev())
            .find(|(_, verdict)| *verdict == wanted)
            .map(|(index, _)| *index)
    };
    last(Verdict::Whole).or_else(|| last(Verdict::LightmapsOnly))
}

/// Whether the used folder `folder` holds a bake of area `area` (its
/// resref) of module `module`. A folder with a fingerprint names its area
/// there. A folder without one, which only a developer's variable lists, is
/// known by its own name or the name of the folder over it, which the bake
/// names after the area (`bake/<round>/<area>/b`). An installed download's
/// set is the area's folder itself. The module's name counts too, for a
/// folder named after it.
fn holds_area(folder: &BakeFolder, area: &str, module: &str) -> bool {
    match &folder.stamp {
        Some(Ok(stamp)) => stamp.area.eq_ignore_ascii_case(area),
        Some(Err(_)) => false,
        None => match &folder.source {
            crate::level_data::BakeSource::Dir(path) => [path.parent(), Some(path.as_path())]
                .into_iter()
                .flatten()
                .filter_map(|path| path.file_name()?.to_str())
                .any(|name| name.eq_ignore_ascii_case(area) || name.eq_ignore_ascii_case(module)),
            crate::level_data::BakeSource::Archive { prefix, .. } => prefix
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .is_some_and(|name| {
                    name.eq_ignore_ascii_case(area) || name.eq_ignore_ascii_case(module)
                }),
        },
    }
}

/// Whether area `area` (its resref) has a bake the game shows: a folder of
/// `used` holds one (`choose_bakes`). A folder without a fingerprint counts
/// for every area, as it is shown whole wherever its lightmaps' names
/// match, and only a developer's variable lists one.
fn takes_bake(used: &[Used], area: &str) -> bool {
    (used.iter()).any(|Used { folder, .. }| match &folder.stamp {
        None => true,
        Some(Ok(stamp)) => stamp.area.eq_ignore_ascii_case(area),
        Some(Err(_)) => false,
    })
}

/// Whether area `area` of module `module` has a used bake that asks for its
/// rooms' surfaces with no lightmap to be dark: the bake's set holds
/// `unlit.txt`. `bake.sh` writes the file for a module whose entry in
/// `data/lights/bake.toml` has `dark_unlit = true`. Nar Shaddaa's tunnels
/// (305nar) have no lightmap, and the game showed them at half of full
/// light, which the owner called too bright (21 November 2026). The area is
/// matched by its resref (`holds_area`), so a KOTOR 1 area such as `m13aa`
/// of module `danm13` is found too. `used` holds the module's used folders.
fn dark_unlit(used: &[Used], area: &str, module: &str) -> bool {
    (used.iter()).any(|Used { folder, .. }| folder.unlit && holds_area(folder, area, module))
}

/// Whether area `area` of module `module` has a used bake whose lightmaps
/// leave out the suns' direct light: the bake's set holds `indirect.txt`
/// (`kjk detail-bake --indirect-sun`). The game then draws the two suns
/// over it: with "Ray-traced direct light", which its "auto" value turns on
/// for such a bake, where the card offers ray queries, and else from each
/// texel's sunlit share in the lightmap's alpha.
fn indirect_bake(used: &[Used], area: &str, module: &str) -> bool {
    (used.iter()).any(|Used { folder, .. }| folder.indirect && holds_area(folder, area, module))
}

/// Under the baked trial, the probes the bake wrote for the rooms of
/// `rooms` (`probes.txt` in a set of `bake_folders`): each one's room, its
/// place (game space) and the light on its six sides. `None` when no set
/// holds a probe of these rooms. A set baked before the bake wrote probes
/// has no file, and the game makes its probes from the lightmaps.
///
/// Under `KJK_PROBE_SUN=on` the probes come from `probes-sun.txt` instead,
/// with their light without the sun and their share of it, and the second
/// part is the sun (`sky_now::Suns`).
///
/// A probe whose room takes its fill from the stored light holds its light
/// without it, and the game adds the fill from the player's own stored
/// lightmap (`stored_fill`). A file of an older bake holds that fill from
/// the games' own lightmaps and has no `format` line. The game takes none
/// of it and makes its probes from the lightmaps.
/// Baked probes loaded from `used` folders: either Phase 3 indirect-only
/// 3D probes (`probes-hybrid.txt`, loaded automatically when present) or legacy
/// trial probes (`probes-sun.txt` / `probes.txt` under `KJK_BAKED_PROBES=on`).
struct LoadedBakedProbes {
    probes: Option<Vec<crate::light_probes::BakedProbe>>,
    suns: crate::sky_now::Suns,
    hybrid: bool,
}

/// Adds the light of the split bake that holds area `area` up for the light
/// the area starts with, and gives the parts it holds. `None` when the bake
/// it shows is not split.
fn light_parts(
    used: &mut [Used],
    area: &str,
    (area_data, classic): (&crate::area_data::AreaData, bool),
) -> Option<Arc<crate::split_light::Index>> {
    let shown = used.iter_mut().rev().find(|used| match &used.folder.stamp {
        Some(Ok(stamp)) => stamp.area.eq_ignore_ascii_case(area),
        _ => true,
    })?;
    let index = Arc::clone(&shown.folder.split.as_ref()?.index);
    let sky = crate::sky_now::SceneSky {
        file: area_data.sky().filter(|_| !classic),
        parts: Some(Arc::clone(&index)),
        ..Default::default()
    };
    let shown_for = crate::sky_now::SkyNow::of(&sky).baked_light();
    shown.folder = shown.folder.lit_for(shown_for.as_ref());
    Some(index)
}

/// What it takes to add an area's split light up for another light than the
/// one it was loaded with, without the scene (`made`).
pub struct Relight {
    resolver: Resolver,
    area: String,
    used: Vec<Used>,
    /// The lightmaps that a split bake gives, with the stored one each stands
    /// for. Its pixels are kept only where the bake adds a share of them.
    lightmaps: Vec<(String, TextureIr)>,
    room_lightmaps: BTreeSet<String>,
    /// The triangles drawn with each of `lightmaps` that keeps its pixels.
    faces: LightmapFaces,
    lit: LitPlaceables,
    rooms: std::collections::HashSet<String>,
}

/// An area's baked light, added up again.
pub struct NewLight {
    /// The lightmaps and their direction maps, by their names in
    /// `LoadedScene::textures`.
    pub lightmaps: BTreeMap<String, TextureIr>,
    pub probes: Vec<crate::light_probes::BakedProbe>,
    pub placeables: BTreeMap<usize, Arc<crate::placeable_light::BakedPlaceable>>,
}

impl Relight {
    fn new(
        (resolver, area): (&Resolver, &str),
        used: Vec<Used>,
        (area_data, room_lightmaps, faces): (
            &crate::area_data::AreaData,
            &BTreeSet<String>,
            &LightmapFaces,
        ),
        stored: &BTreeMap<String, TextureIr>,
        (lit, rooms): (LitPlaceables, &[RoomView]),
    ) -> Relight {
        let own = own_lights(area_data);
        let lightmaps: Vec<(String, TextureIr)> = (stored.iter())
            .filter(|(name, _)| !holds_own(&own, room_lightmaps, name))
            .filter_map(|(name, texture)| {
                let (folder, _) = lightmap_source(&used, room_lightmaps, name)?;
                folder.split.as_ref()?;
                let filled = folder.fills.contains_key(name) || folder.floors.contains_key(name);
                let mips = if filled { texture.mips.clone() } else { Vec::new() };
                Some((name.clone(), TextureIr { mips, ..without_pixels(texture) }))
            })
            .collect();
        let faces = (lightmaps.iter())
            .filter(|(_, texture)| !texture.mips.is_empty())
            .filter_map(|(name, _)| Some((name.clone(), faces.get(name)?.clone())))
            .collect();
        Relight {
            resolver: resolver.clone(),
            area: area.to_string(),
            used,
            lightmaps,
            room_lightmaps: room_lightmaps.clone(),
            faces,
            lit,
            rooms: room_names(rooms),
        }
    }

    /// The area's light for `light`. It takes long, so it runs beside the
    /// game.
    pub fn made(&self, light: &crate::sky_now::BakedLight) -> NewLight {
        let used: Vec<Used> = (self.used.iter())
            .map(|used| Used { folder: used.folder.lit_for(Some(light)), ..used.clone() })
            .collect();
        let made = par_map(&self.lightmaps, |(name, stored)| {
            drawn_lightmap(&used, &self.room_lightmaps, &self.faces, name, stored)
        });
        let mut lightmaps = BTreeMap::new();
        for ((name, _), made) in self.lightmaps.iter().zip(made) {
            let Some((lightmap, ways, _)) = made else { continue };
            if let Some(ways) = ways {
                lightmaps.insert(format!("{name}{DIR_LIGHTMAP_SUFFIX}"), ways);
            }
            lightmaps.insert(name.clone(), lightmap);
        }
        let (none, no_dead) = (BTreeMap::new(), BTreeSet::new());
        let stored = Stored {
            resolver: &self.resolver,
            lightmaps: &none,
            dead_klms: &no_dead,
        };
        NewLight {
            lightmaps,
            probes: baked_probes((stored, &used), &self.rooms, true).probes.unwrap_or(Vec::new()),
            placeables: baked_placeables((stored, &used), &self.area, &self.lit, &[], &[], true),
        }
    }
}

/// `texture` without its pixels.
fn without_pixels(texture: &TextureIr) -> TextureIr {
    TextureIr {
        width: texture.width,
        height: texture.height,
        encoding: texture.encoding,
        mips: Vec::new(),
        cube: texture.cube,
        frames: texture.frames,
        facts: texture.facts.clone(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

fn room_names(rooms: &[RoomView]) -> std::collections::HashSet<String> {
    rooms.iter().map(|room| room.name.to_ascii_lowercase()).collect()
}

/// The light pictures that the mods hold on their own for the area's rooms.
fn own_lights(area_data: &crate::area_data::AreaData) -> Vec<Used> {
    (area_data.room_lights().iter())
        .filter_map(|source| read_bake_source(crate::level_data::BakeSource::room_lights(source)))
        .map(|folder| Used { folder, using: FolderUse::Lightmaps, fit: None })
        .collect()
}

/// Whether a picture of `own` comes before the bake's for lightmap `name`.
fn holds_own(own: &[Used], room_lightmaps: &BTreeSet<String>, name: &str) -> bool {
    let key = name.to_ascii_lowercase();
    room_lightmaps.contains(&key) && own.iter().any(|own| own.folder.lightmaps.contains_key(&key))
}

/// The sky of an area with the bakes `used`, whose suns are `baked`. Says in
/// the log when the bake was made for another sky than the area's file.
fn scene_sky(
    area_data: &crate::area_data::AreaData,
    used: &[Used],
    (baked, parts): (
        crate::sky_now::Suns,
        Option<Arc<crate::split_light::Index>>,
    ),
    (area_baked, classic): (bool, bool),
) -> crate::sky_now::SceneSky {
    let file = area_data.sky().filter(|_| !classic);
    let shown = used.last().filter(|_| area_baked);
    let record = shown
        .and_then(|used| used.folder.source.read_text(crate::sky_now::RECORD_FILE))
        .and_then(|text| crate::sky_now::Record::parse(&text));
    let sky = crate::sky_now::SceneSky {
        file,
        baked,
        record,
        parts,
    };
    if let (Some(_), Some(shown)) = (&sky.file, shown) {
        let (area, bake) = (area_data.area(), shown.folder.source.label());
        match (&sky.record, sky.misfit()) {
            (None, _) => bevy::log::info!(
                "sky: {area}: the bake in {bake} does not say which sky it was made for, and is shown as it is"
            ),
            (Some(_), Some(why)) => bevy::log::warn!(
                "sky: {area}: the bake in {bake} no longer fits the sky file: {why}. Bake the area again"
            ),
            (Some(_), None) => {
                bevy::log::info!("sky: {area}: the bake in {bake} was made for this sky")
            }
        }
    }
    sky
}

fn baked_probes(
    (stored, used): (Stored, &[Used]),
    names: &std::collections::HashSet<String>,
    area_baked: bool,
) -> LoadedBakedProbes {
    let empty = LoadedBakedProbes {
        probes: None,
        suns: Default::default(),
        hybrid: false,
    };
    if !area_baked {
        return empty;
    }
    let fallen_back: std::collections::HashSet<String> = used
        .iter()
        .filter_map(|u| u.fit.as_ref())
        .flat_map(|fit| fit.differing.values().flatten())
        .map(|room| room.to_ascii_lowercase())
        .collect();
    if crate::light_probes::hybrid_enabled() {
        let mut probes = Vec::new();
        let mut suns = crate::sky_now::Suns::default();
        for Used { folder, .. } in used.iter().rev() {
            if let Some(bin) = folder.hybrid_probes() {
                if bin.format != crate::bake_fingerprint::FORMAT {
                    continue;
                }
                if let Some((way, col)) = bin.sun1 {
                    suns.first = Some(crate::sky_now::Sun {
                        way: bevy::math::Vec3::from(way).normalize_or_zero(),
                        colour: bevy::math::Vec3::from(col),
                    });
                    suns.curve = Some(bevy::math::Vec3::ONE);
                }
                if let Some((way, col)) = bin.sun2 {
                    suns.second = Some(crate::sky_now::Sun {
                        way: bevy::math::Vec3::from(way).normalize_or_zero(),
                        colour: bevy::math::Vec3::from(col),
                    });
                }
                let maps: Vec<crate::stored_fill::StoredMap> = bin
                    .maps
                    .into_iter()
                    .map(|(name, width, height)| crate::stored_fill::StoredMap {
                        name: name.to_ascii_lowercase(),
                        width,
                        height,
                    })
                    .collect();
                let mut fills = StoredFills::new(stored, folder);
                for p in bin.probes {
                    let Some(room_name) = bin.rooms.get(usize::from(p.room_idx)) else {
                        continue;
                    };
                    let room = room_name.to_ascii_lowercase();
                    if !names.contains(&room) || fallen_back.contains(&room) {
                        continue;
                    }
                    let parts = p.stored_ref.and_then(|(m, t)| {
                        maps.get(usize::from(m))
                            .and_then(|map| fills.parts(map, t as usize))
                    });
                    let light = std::array::from_fn(|side| {
                        let side_lin = bevy::math::Vec3::from(p.indirect[side]);
                        match parts {
                            Some((stored_px, fill, floor)) => crate::stored_fill::with_fill_linear(
                                side_lin, stored_px, fill, floor,
                            ),
                            None => side_lin,
                        }
                    });
                    probes.push(crate::light_probes::BakedProbe {
                        room,
                        at: bevy::math::Vec3::from(p.at),
                        light,
                        direct_scale: p.direct_scale,
                        sun: p.sun1_vis,
                        sun2: p.sun2_vis,
                    });
                }
                fills.report("probes-hybrid");
                break;
            }
            let Some(text) = folder.source.read_text(crate::light_probes::HYBRID_FILE) else {
                continue;
            };
            let mut lines = text
                .lines()
                .filter(|line| !line.starts_with('#'))
                .peekable();
            let mut format = None;
            let mut maps = Vec::new();
            while let Some(line) = lines.peek() {
                if let Some(number) = line.strip_prefix("format ") {
                    format = number.trim().parse::<u32>().ok();
                } else if let Some(map) = crate::stored_fill::StoredMap::parse(line) {
                    maps.push(map);
                } else {
                    break;
                }
                lines.next();
            }
            if format != Some(crate::bake_fingerprint::FORMAT) {
                continue;
            }
            let mut fills = StoredFills::new(stored, folder);
            for line in lines {
                let mut words = line.split_whitespace();
                let Some(first) = words.next() else {
                    continue;
                };
                if first == "sun" || first == "sun2" {
                    let numbers: Vec<f32> = words.filter_map(|word| word.parse().ok()).collect();
                    if numbers.len() == 6 {
                        let sun = Some(crate::sky_now::Sun {
                            way: bevy::math::Vec3::from_slice(&numbers[..3]).normalize_or_zero(),
                            colour: bevy::math::Vec3::from_slice(&numbers[3..6]),
                        });
                        if first == "sun" {
                            suns.first = sun;
                            suns.curve = Some(bevy::math::Vec3::ONE);
                        } else {
                            suns.second = sun;
                        }
                    }
                    continue;
                }
                let room = first.to_ascii_lowercase();
                if !names.contains(&room) || fallen_back.contains(&room) {
                    continue;
                }
                let words: Vec<&str> = words.collect();
                let (words, stored_ref) = match words.split_last() {
                    Some((last, rest)) if last.starts_with('@') => {
                        let Some((map, texel)) = crate::stored_fill::parse_word(last) else {
                            continue;
                        };
                        let Some(map) = maps.get(map) else {
                            continue;
                        };
                        (rest, Some((map, texel)))
                    }
                    _ => (&words[..], None),
                };
                let numbers: Vec<f32> = words.iter().filter_map(|word| word.parse().ok()).collect();
                if numbers.len() != 24 {
                    continue;
                }
                let at = bevy::math::Vec3::from_slice(&numbers[..3]);
                let direct_scale = numbers[3];
                let sun1_vis = numbers[4];
                let sun2_vis = numbers[5];
                let raw_sides = &numbers[6..];
                let parts = stored_ref.and_then(|(map, texel)| fills.parts(map, texel));
                let light = std::array::from_fn(|side| {
                    let side_lin = bevy::math::Vec3::from_slice(&raw_sides[3 * side..3 * side + 3]);
                    match parts {
                        Some((stored_px, fill, floor)) => {
                            crate::stored_fill::with_fill_linear(side_lin, stored_px, fill, floor)
                        }
                        None => side_lin,
                    }
                });
                probes.push(crate::light_probes::BakedProbe {
                    room,
                    at,
                    light,
                    direct_scale,
                    sun: sun1_vis,
                    sun2: sun2_vis,
                });
            }
            fills.report("probes-hybrid");
            break;
        }
        if !probes.is_empty() {
            return LoadedBakedProbes {
                probes: Some(probes),
                suns,
                hybrid: true,
            };
        }
    }
    // The owner preferred the probes made from the lightmaps, so the legacy
    // bake's probes are read only under `KJK_BAKED_PROBES=on`.
    if std::env::var("KJK_BAKED_PROBES").map_or(true, |value| value != "on") {
        return empty;
    }
    let live_sun = std::env::var("KJK_PROBE_SUN").is_ok_and(|value| value == "on");
    let mut probes = Vec::new();
    let mut suns = crate::sky_now::Suns::default();
    for Used { folder, .. } in used {
        let file = if live_sun {
            "probes-sun.txt"
        } else {
            "probes.txt"
        };
        let Some(text) = folder.source.read_text(file) else {
            continue;
        };
        let mut lines = text
            .lines()
            .filter(|line| !line.starts_with('#'))
            .peekable();
        let mut format = None;
        let mut maps = Vec::new();
        while let Some(line) = lines.peek() {
            if let Some(number) = line.strip_prefix("format ") {
                format = number.trim().parse::<u32>().ok();
            } else if let Some(map) = crate::stored_fill::StoredMap::parse(line) {
                maps.push(map);
            } else {
                break;
            }
            lines.next();
        }
        if format != Some(crate::bake_fingerprint::FORMAT) {
            warn!(
                "{}/{file} is of an older bake (format {}, where the game reads format {}), so the game makes its probes from the lightmaps",
                folder.source.label(),
                format.map_or("none".to_string(), |format| format.to_string()),
                crate::bake_fingerprint::FORMAT
            );
            continue;
        }
        let mut fills = StoredFills::new(stored, folder);
        for line in lines {
            let mut words = line.split_whitespace();
            let Some(first) = words.next() else {
                continue;
            };
            if live_sun && first == "sun" {
                let numbers: Vec<f32> = words.filter_map(|word| word.parse().ok()).collect();
                if numbers.len() == 9 {
                    suns.first = Some(crate::sky_now::Sun {
                        way: bevy::math::Vec3::from_slice(&numbers[..3]).normalize_or_zero(),
                        colour: bevy::math::Vec3::from_slice(&numbers[3..6]),
                    });
                    suns.curve = Some(bevy::math::Vec3::from_slice(&numbers[6..9]));
                }
                continue;
            }
            let room = first.to_ascii_lowercase();
            if !names.contains(&room) || fallen_back.contains(&room) {
                continue;
            }
            let words: Vec<&str> = words.collect();
            // The stored texel of the probe's fill, the last word where it
            // has one.
            let (words, stored) = match words.split_last() {
                Some((last, rest)) if last.starts_with('@') => {
                    let Some((map, texel)) = crate::stored_fill::parse_word(last) else {
                        continue;
                    };
                    let Some(map) = maps.get(map) else {
                        continue;
                    };
                    (rest, Some((map, texel)))
                }
                _ => (&words[..], None),
            };
            let numbers: Vec<f32> = words.iter().filter_map(|word| word.parse().ok()).collect();
            let (share, light) = match (live_sun, numbers.len()) {
                (true, 22) => (numbers[3], &numbers[4..]),
                (false, 21) => (0.0, &numbers[3..]),
                _ => continue,
            };
            let at = bevy::math::Vec3::from_slice(&numbers[..3]);
            let parts = stored.and_then(|(map, texel)| fills.parts(map, texel));
            let light = std::array::from_fn(|side| {
                let light = bevy::math::Vec3::from_slice(&light[3 * side..3 * side + 3]);
                match parts {
                    // The live sun's probes hold linear light before the
                    // curve, and the others a level as the lightmaps store
                    // it.
                    Some((stored, fill, floor)) if live_sun => {
                        crate::stored_fill::with_fill_linear(light, stored, fill, floor)
                    }
                    Some((stored, fill, floor)) => {
                        crate::stored_fill::with_fill(light, stored, fill, floor)
                    }
                    None => light,
                }
            });
            probes.push(crate::light_probes::BakedProbe {
                room,
                at,
                light,
                direct_scale: 0.0,
                sun: share,
                sun2: 0.0,
            });
        }
        fills.report("probes");
    }
    if probes.is_empty() {
        return empty;
    }
    LoadedBakedProbes {
        probes: Some(probes),
        suns,
        hybrid: false,
    }
}

const DEAD_KLM_FLOOR: f32 = 0.85;

/// Where an area's load finds its stored lightmaps: the resolver, and the
/// stored lightmaps that baked ones replaced (`baked_lightmaps`).
#[derive(Clone, Copy)]
struct Stored<'a> {
    resolver: &'a Resolver,
    lightmaps: &'a BTreeMap<String, TextureIr>,
    dead_klms: &'a BTreeSet<String>,
}

/// The stored lightmaps that the probes and placeables of a bake's set read
/// their fill from (`stored_fill`), each decoded once, with the set's fills
/// and floors.
struct StoredFills<'a> {
    stored: Stored<'a>,
    folder: &'a BakeFolder,
    texels: BTreeMap<String, Option<crate::stored_fill::StoredTexels>>,
    /// How many places named a lightmap that the game could not read.
    missed: usize,
}

impl<'a> StoredFills<'a> {
    fn new(stored: Stored<'a>, folder: &'a BakeFolder) -> StoredFills<'a> {
        StoredFills {
            stored,
            folder,
            texels: BTreeMap::new(),
            missed: 0,
        }
    }

    /// The stored level at texel `texel` of `map`, and the fill and the
    /// floor the set gives that lightmap. `None` where the set gives it
    /// neither, or where the stored lightmap does not read.
    fn parts(
        &mut self,
        map: &crate::stored_fill::StoredMap,
        texel: usize,
    ) -> Option<(Vec3, Option<f32>, Option<f32>)> {
        let fill = self.folder.fills.get(&map.name).copied();
        let floor = self.folder.floors.get(&map.name).copied().or_else(|| {
            self.stored
                .dead_klms
                .contains(&map.name)
                .then_some(DEAD_KLM_FLOOR)
        });
        if fill.is_none() && floor.is_none() {
            return None;
        }
        let (u, v) = map.uv(texel)?;
        let Stored {
            resolver,
            lightmaps,
            ..
        } = self.stored;
        let texels = self.texels.entry(map.name.clone()).or_insert_with(|| {
            // The rooms' lightmaps have loaded by now (`baked_lightmaps`).
            (lightmaps.get(&map.name.to_ascii_lowercase()).cloned())
                .or_else(|| {
                    let parsed = resolver.read_texture(&map.name)?.ok()?;
                    let txi =
                        texture_txi(Some(&parsed), |restype| resolver.read(&map.name, restype));
                    TextureIr::from_texture(&parsed, txi.as_ref())
                })
                .and_then(|texture| crate::stored_fill::StoredTexels::of(&texture))
        });
        let Some(texels) = texels else {
            self.missed += 1;
            return None;
        };
        Some((texels.at(u, v), fill, floor))
    }

    /// One warning for the places whose stored lightmap did not read.
    fn report(&self, what: &str) {
        if self.missed > 0 {
            warn!(
                "{} {what} of the bake in {} take no fill, because their stored lightmap does not read",
                self.missed,
                self.folder.source.label()
            );
        }
    }
}

/// Each lit placeable of the scene, by its object: its model's number in
/// the scene, its name and which of its meshes the bake may light.
type LitPlaceables = BTreeMap<u32, (usize, String, Arc<Vec<bool>>)>;

/// The placeables of `lit` by the number under which a set's
/// `placeables.txt` holds their light, each with its own object and its
/// model's name. A set without exact lines names each placeable by its own
/// number. A set with them names a placeable by the number of the baked
/// placeable it matches (`Fit::placeables`), so a placeable that a mod adds
/// before it does not take its light away. A placeable that matches none
/// is left out and keeps its usual light.
fn light_numbers<'a>(
    lit: &'a LitPlaceables,
    fit: Option<&crate::bake_fingerprint::Fit>,
) -> BTreeMap<u32, (u32, &'a str)> {
    (lit.iter())
        .filter_map(|(object, (_, name, _))| {
            let baked = match fit {
                None => *object,
                Some(fit) => u32::try_from(*fit.placeables.get(&(*object as usize))?).ok()?,
            };
            Some((baked, (*object, name.as_str())))
        })
        .collect()
}

/// Under the baked trial, the baked light of the placeables in `lit` that
/// the sets of `used` hold for area `area`, by each one's model in the
/// scene. `lit` gives each placeable with a mesh the bake may light its
/// model's number and name and which of its meshes those are, by its object
/// (`placeable_light::bends`). A skinned or dangling mesh keeps the probes,
/// whatever the set holds. Empty under `KJK_PLACEABLE_LIGHT=probes`.
fn baked_placeables(
    (stored, used): (Stored, &[Used]),
    area: &str,
    lit: &LitPlaceables,
    models: &[Placed],
    rooms: &[RoomView],
    area_baked: bool,
) -> BTreeMap<usize, Arc<crate::placeable_light::BakedPlaceable>> {
    let mut found = BTreeMap::new();
    if !area_baked || !crate::placeable_light::baked_light() || lit.is_empty() {
        return found;
    }
    // Rooms whose baked lightmap was dead and rescued from the stored lightmap:
    // only placeables inside those rooms drop near-zero baked vertex light, so
    // legitimately dark placeables in healthy rooms keep their bake.
    let dead_room_bounds: Vec<(bevy::math::Vec3, bevy::math::Vec3)> = if stored.dead_klms.is_empty()
    {
        Vec::new()
    } else {
        rooms
            .iter()
            .filter_map(|room| {
                let model_idx = room.model?;
                let has_dead = models[model_idx].ir.meshes.iter().any(|mesh| {
                    mesh.lightmap
                        .as_deref()
                        .is_some_and(|lm| stored.dead_klms.contains(&lm.to_ascii_lowercase()))
                });
                if !has_dead || room.floor.is_empty() {
                    return None;
                }
                let (mut low, mut high) = (bevy::math::Vec3::MAX, bevy::math::Vec3::MIN);
                for tri in &room.floor {
                    for v in tri {
                        let p = bevy::math::Vec3::from_array(*v);
                        low = low.min(p);
                        high = high.max(p);
                    }
                }
                // Pad XY slightly for wall-hugging placeables (footlockers, consoles)
                // and Z for ceiling/floor height inside the room.
                Some((
                    low - bevy::math::Vec3::new(1.5, 1.5, 1.0),
                    high + bevy::math::Vec3::new(1.5, 1.5, 4.0),
                ))
            })
            .collect()
    };
    let in_dead_room = |model_idx: usize| -> bool {
        if dead_room_bounds.is_empty() {
            return false;
        }
        let pos = bevy::math::Vec3::from_array(models[model_idx].offset);
        dead_room_bounds
            .iter()
            .any(|&(low, high)| pos.cmpge(low).all() && pos.cmple(high).all())
    };
    // A set without exact lines whose placeables are not the game's gives
    // none of their light (`choose_bakes`). Only the set chosen for this
    // area is read. A set without a fingerprint, which only a developer's
    // variable lists, is read for every area.
    let used = (used.iter()).filter(|Used { folder, using, .. }| {
        *using == FolderUse::Whole
            && match &folder.stamp {
                Some(Ok(stamp)) => stamp.area.eq_ignore_ascii_case(area),
                _ => true,
            }
    });
    for Used { folder, fit, .. } in used {
        let numbers = light_numbers(lit, fit.as_deref());
        let names: BTreeMap<u32, &str> = (numbers.iter())
            .map(|(baked, (_, name))| (*baked, *name))
            .collect();
        let mut fills = StoredFills::new(stored, folder);
        let mut fill = |map: &crate::stored_fill::StoredMap, texel: usize, light: [f32; 3]| {
            let light = Vec3::from_array(light);
            (fills.parts(map, texel))
                .map_or(light, |(stored, fill, floor)| {
                    crate::stored_fill::with_fill(light, stored, fill, floor)
                })
                .to_array()
        };
        let read = folder.placeables(area, &names, &mut fill);
        fills.report("placeables");
        for (baked, mut light) in read {
            let Some((object, _)) = numbers.get(&baked) else {
                continue;
            };
            if let Some((model, _, meshes)) = lit.get(object) {
                for (mesh, kept) in light.meshes.iter_mut().zip(meshes.iter()) {
                    if !kept {
                        *mesh = None;
                    }
                }
                if in_dead_room(*model) {
                    let max_channel = light
                        .meshes
                        .iter()
                        .flatten()
                        .flatten()
                        .flat_map(|rgb| rgb.iter().copied())
                        .fold(0.0f32, f32::max);
                    if max_channel < 0.015 {
                        continue;
                    }
                }
                found.insert(*model, Arc::new(light));
            }
        }
    }
    bevy::log::info!(
        "{area}: {} placeables have a mesh the bake may light, and {} of them take the bake's light",
        lit.len(),
        found.len()
    );
    found
}

/// The folders of baked lightmaps that `KJK_DETAIL_BAKES` names (one folder a
/// line, for a run that goes through many areas such as `walk::step`). A line
/// that starts with `#` is a comment. Single-area overrides use `--bake <folder>`.
fn variable_folders() -> Vec<std::path::PathBuf> {
    let mut folders = Vec::new();
    if let Some(list) = std::env::var_os("KJK_DETAIL_BAKES").filter(|list| !list.is_empty()) {
        match std::fs::read_to_string(&list) {
            Ok(text) => folders.extend(
                (text.lines())
                    .map(str::trim)
                    .filter(|line| !line.is_empty() && !line.starts_with('#'))
                    .map(std::path::PathBuf::from),
            ),
            Err(error) => warn!("KJK_DETAIL_BAKES: {}: {error}", list.to_string_lossy()),
        }
    }
    folders
}

/// Adds `fill` times the stored lightmap's linear light to a baked
/// lightmap. A room with no lamp that the level art shows was lit by lamps
/// the games never shipped, and its stored lightmap is all that is left of
/// them. The bake holds the room's lamps alone, so that its files carry
/// nothing of the game's own lightmaps, and the stored light comes from the
/// player's files here.
///
/// The numbers are the bake's (`stored_fill`).
/// With `floor` the stored light times `fill` is the least the texel shows,
/// and not added (`BAKED_FLOORS`). `faces` are the triangles that the room
/// meshes draw with the lightmap (`StoredTexels::levels`).
fn add_stored_fill(
    picture: &mut image::RgbaImage,
    stored: &TextureIr,
    faces: &[LightmapFace],
    fill: f32,
    floor: bool,
) {
    use crate::stored_fill::{GAIN, GAMMA, level_of, linear_of};
    let Some(texels) = crate::stored_fill::StoredTexels::of(stored) else {
        return;
    };
    let levels = texels.levels(faces, (picture.width() as usize, picture.height() as usize));
    for (pixel, stored) in picture.pixels_mut().zip(levels) {
        let added = stored.powf(GAMMA) * fill;
        // The baked level back to linear light, with its easing undone.
        let level = Vec3::new(
            f32::from(pixel[0]),
            f32::from(pixel[1]),
            f32::from(pixel[2]),
        ) / 255.0
            * GAIN;
        let light = if floor {
            linear_of(level).max(added)
        } else {
            linear_of(level) + added
        };
        // And the sum eased again, as the bake eases it.
        let level = level_of(light);
        let bytes = (level / GAIN).clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
        pixel[0] = bytes.x.round() as u8;
        pixel[1] = bytes.y.round() as u8;
        pixel[2] = bytes.z.round() as u8;
    }
}

/// Adds the stored fill and floor to a `.klm` lightmap, and makes its smaller
/// levels from the result, as `decode_klm` makes them from the bake's light.
/// A `.klm` texel is linear light at its whole level, with no 1 / `GAIN` and
/// no easing, so the fill is added to it directly, as it is to a hybrid
/// probe's linear light (`stored_fill::with_fill_linear`). The texel then
/// shows its lamps plus `fill` times the stored light, and at least `floor`
/// times the stored light. The sunlit share in alpha does not change. `faces`
/// are the triangles that the room meshes draw with the lightmap
/// (`StoredTexels::levels`).
fn add_stored_fill_klm(
    klm: &mut TextureIr,
    stored: &TextureIr,
    faces: &[LightmapFace],
    fill: Option<f32>,
    floor: Option<f32>,
) {
    use asset_odyssey::lightmap::{decode_rgba16f_f32, halve_rgba16f, pack_texel};
    let Some(texels) = crate::stored_fill::StoredTexels::of(stored) else {
        return;
    };
    let (mut w, mut h) = (klm.width as usize, klm.height as usize);
    let Some((first, smaller)) = klm.mips.split_first_mut() else {
        return;
    };
    let Some(pixels) = decode_rgba16f_f32(first, w, h) else {
        return;
    };
    let mut above: Vec<u8> = (pixels.into_iter().zip(texels.levels(faces, (w, h))))
        .flat_map(|([r, g, b, a], stored)| {
            let light =
                crate::stored_fill::with_fill_linear(Vec3::new(r, g, b), stored, fill, floor);
            pack_texel([light.x, light.y, light.z, a])
        })
        .collect();
    first.clone_from(&above);
    for mip in smaller {
        above = halve_rgba16f(&above, w, h);
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
        mip.clone_from(&above);
    }
}

/// True when a decoded `.klm` lightmap has near-zero linear brightness while
/// the vanilla stored lightmap it replaces has usable illumination.
pub fn klm_is_dead(klm: &TextureIr, stored: &TextureIr) -> bool {
    let Some(mip) = klm.mips.first() else {
        return false;
    };
    let Some(total) = (klm.width as usize).checked_mul(klm.height as usize) else {
        return false;
    };
    let Some(byte_len) = total.checked_mul(8) else {
        return false;
    };
    if total == 0 || mip.len() < byte_len {
        return false;
    }
    let luma_limit = 0.003 * total as f32;
    let lit_limit = ((total as f32) * 0.02).ceil() as usize;
    let (mut sum_luma, mut lit_count) = (0.0f32, 0usize);
    for px in mip[..byte_len].as_chunks::<8>().0 {
        let r = asset_odyssey::lightmap::f16_to_f32(u16::from_le_bytes([px[0], px[1]]));
        let g = asset_odyssey::lightmap::f16_to_f32(u16::from_le_bytes([px[2], px[3]]));
        let b = asset_odyssey::lightmap::f16_to_f32(u16::from_le_bytes([px[4], px[5]]));
        let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.0);
        sum_luma += luma;
        if luma > 0.01 {
            lit_count += 1;
        }
        if sum_luma >= luma_limit || lit_count >= lit_limit {
            return false;
        }
    }
    let klm_mean = sum_luma / total as f32;
    let Some(texels) = crate::stored_fill::StoredTexels::of(stored) else {
        return false;
    };
    let (w, h) = (stored.width.max(1) as usize, stored.height.max(1) as usize);
    let (mut stored_sum, mut stored_max) = (0.0f32, 0.0f32);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let lin = texels.at(u, v).powf(crate::stored_fill::GAMMA);
            let luma = 0.2126 * lin.x + 0.7152 * lin.y + 0.0722 * lin.z;
            stored_sum += luma;
            stored_max = stored_max.max(luma);
        }
    }
    let stored_mean = stored_sum / (w * h) as f32;
    stored_mean > (klm_mean * 8.0).max(0.002) && stored_max > 0.015
}

/// Puts each baked lightmap of the folders `used` in the place of the
/// stored lightmap of its name in `textures` (`detail_baked`), and gives
/// back the stored lightmaps it replaced along with any dead-`.klm` lightmap
/// names that fell back to stored floor, by name in lower case.
/// `room_lightmaps` names, in lower case, the lightmaps that the area's
/// room meshes draw, and `faces` holds the triangles they draw with each.
/// Under a bake, a picture that a mod holds on its own in `rooms/light/`
/// (`shared_model`) comes before the folder's.
fn baked_lightmaps(
    used: &[Used],
    area_data: &crate::area_data::AreaData,
    room_lightmaps: &BTreeSet<String>,
    faces: &LightmapFaces,
    textures: &mut BTreeMap<String, TextureIr>,
) -> (BTreeMap<String, TextureIr>, BTreeSet<String>) {
    let mut stored = BTreeMap::new();
    let mut dead_klms = BTreeSet::new();
    if used.is_empty() {
        return (stored, dead_klms);
    }
    let own = own_lights(area_data);
    let holder = |name: &str| {
        if holds_own(&own, room_lightmaps, name) { own.as_slice() } else { used }
    };
    let entries: Vec<(String, TextureIr)> = textures
        .iter()
        .filter(|(name, _)| {
            lightmap_source(holder(name), room_lightmaps, &name.to_ascii_lowercase()).is_some()
        })
        .map(|(name, tex)| (name.clone(), tex.clone()))
        .collect();
    let decoded = par_map(&entries, |(name, tex)| {
        let (baked, dir, dead) =
            drawn_lightmap(holder(name), room_lightmaps, faces, name, tex)?;
        Some((name.clone(), baked, dir, dead))
    });
    let mut dir_maps = Vec::new();
    for item in decoded.into_iter().flatten() {
        let (name, baked, dir, dead) = item;
        let key = name.to_ascii_lowercase();
        if let Some(slot) = textures.get_mut(&name) {
            stored.insert(key.clone(), std::mem::replace(slot, baked));
            if dead {
                dead_klms.insert(key);
            }
            if let Some(dir_ir) = dir {
                dir_maps.push((format!("{name}{DIR_LIGHTMAP_SUFFIX}"), dir_ir));
            }
        }
    }
    for (key, dir_ir) in dir_maps {
        textures.insert(key, dir_ir);
    }
    (stored, dead_klms)
}

/// The lightmap `name` and its direction map as the graphics card takes them,
/// and whether the bake's was dead (`detail_baked_with_fill`).
fn drawn_lightmap(
    used: &[Used],
    room_lightmaps: &BTreeSet<String>,
    faces: &LightmapFaces,
    name: &str,
    stored: &TextureIr,
) -> Option<(TextureIr, Option<TextureIr>, bool)> {
    let (baked, dir, dead) = detail_baked_with_fill(used, room_lightmaps, faces, name, stored)?;
    let baked = crate::scene::fit_to_gpu(&baked, Some(name)).unwrap_or(baked);
    let dir = dir.map(|dir| crate::scene::fit_to_gpu(&dir, None).unwrap_or(dir));
    Some((baked, dir, dead))
}

pub(crate) fn load_dir_lightmap(
    source: &crate::level_data::BakeSource,
    file: &str,
) -> Option<TextureIr> {
    let bytes = source.read(file)?;
    let rgba = match image::load_from_memory(&bytes) {
        Ok(img) => img.into_rgba8(),
        Err(error) => {
            warn!(
                "directional lightmap {}/{file} does not read: {error}",
                source.label()
            );
            return None;
        }
    };
    let (width, height) = (rgba.width(), rgba.height());
    let mut facts =
        asset_odyssey::texture::TextureFacts::from_txi(&fmt_odyssey::txi::Txi::default(), true);
    facts.clamp = true;
    Some(TextureIr {
        width,
        height,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: vec![rgba.into_raw()],
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// Where the picture of a lightmap of the area comes from (`lightmap_source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picture<'a> {
    /// A linear HDR `.klm` lightmap made by the Phase 2+ baker.
    Klm(&'a str),
    /// The PNG the bake made of it, with the folder's fill and floor.
    Png(&'a str),
    /// The player's stored lightmap at half its light, because the folder
    /// names it in `stored.txt`. The folder's fill and floor apply as to a
    /// PNG.
    Stored,
    /// The player's stored lightmap at half its light, with no fill and no
    /// floor. This is a room lightmap whose PNG does not fit the player's
    /// rooms, or one that the bake never saw.
    FallBack,
}

/// Where the picture of lightmap `key` (in lower case) comes from: the last
/// folder of `used` that knows it, and how. `None` where the game keeps the
/// stored lightmap as it is.
///
/// A folder with exact lines judges only the lightmaps of the room meshes
/// (`room_lightmaps`). The shader doubles every lightmapped room surface of
/// a baked area, because a PNG is stored at half its level. A room
/// lightmap that the game cannot show from a PNG is therefore drawn from
/// its stored lightmap at half its light, so that it shows its stored
/// light. The fill and the floor were made for the PNG, so they do not
/// apply to it. A backdrop the bake knew and left alone, and did not name
/// in `stored.txt`, is kept as it is, so it shows at twice its stored
/// light, as the owner approved.
fn lightmap_source<'a>(
    used: &'a [Used],
    room_lightmaps: &BTreeSet<String>,
    key: &str,
) -> Option<(&'a BakeFolder, Picture<'a>)> {
    let room = room_lightmaps.contains(key);
    (used.iter().rev()).find_map(|Used { folder, fit, .. }| {
        let folder: &'a BakeFolder = folder;
        let fit = fit.as_deref().filter(|_| room);
        if let Some(file) = folder.lightmaps.get(key) {
            let fits = fit.is_none_or(|fit| fit.matching.contains(key));
            let picture = if !fits {
                Picture::FallBack
            } else if file.ends_with(".klm") {
                Picture::Klm(file.as_str())
            } else {
                Picture::Png(file.as_str())
            };
            return Some((folder, picture));
        }
        if folder.stored.contains(key) {
            return Some((folder, Picture::Stored));
        }
        fit.filter(|fit| !fit.backdrops.contains(key))
            .map(|_| (folder, Picture::FallBack))
    })
}

/// Decodes a single baked lightmap `name` directly from `source` (folder or
/// packed archive) over the stored `texture`, without writing any file to disk.
pub fn detail_baked_from_source(
    source: &crate::level_data::BakeSource,
    name: &str,
    texture: &TextureIr,
) -> Option<TextureIr> {
    let folder = load_bake_source(source.clone())?;
    let used = vec![Used {
        folder,
        using: FolderUse::Whole,
        fit: None,
    }];
    let rooms = BTreeSet::new();
    let (baked, _, _) =
        detail_baked_with_fill(&used, &rooms, &LightmapFaces::new(), name, texture)?;
    Some(baked)
}

/// The picture the game draws for the stored lightmap `texture` of name
/// `name`, from the folders `used` (`lightmap_source`). `None` where the
/// game keeps the stored lightmap. A PNG is the larger lightmap
/// `kjk detail-bake` made (`docs/LIGHTING-PLAN.md`, step 10). A picture made
/// from the stored lightmap is at its stored light (`stored_fill::backdrop`).
/// The picture keeps the stored one's facts and has one level, because a
/// smaller level would mix the light of faces that lie side by side on the
/// lightmap.
#[cfg(feature = "probes")]
fn detail_baked(
    used: &[Used],
    room_lightmaps: &BTreeSet<String>,
    name: &str,
    texture: &TextureIr,
) -> Option<(TextureIr, Option<TextureIr>)> {
    let faces = LightmapFaces::new();
    let (baked, dir, _) = detail_baked_with_fill(used, room_lightmaps, &faces, name, texture)?;
    Some((baked, dir))
}

fn detail_baked_with_fill(
    used: &[Used],
    room_lightmaps: &BTreeSet<String>,
    faces: &LightmapFaces,
    name: &str,
    texture: &TextureIr,
) -> Option<(TextureIr, Option<TextureIr>, bool)> {
    let key = name.to_ascii_lowercase();
    let (folder, source) = lightmap_source(used, room_lightmaps, &key)?;
    let faces = faces.get(&key).map_or(&[][..], Vec::as_slice);
    if texture.cube || texture.frames > 1 {
        return None;
    }
    if let Picture::Klm(file) = source {
        return match folder.klm(file) {
            Some((mut klm, dir)) => {
                let fill = folder.fills.get(&key).copied();
                let mut floor = folder.floors.get(&key).copied();
                // A split bake is dark at night, and rightly so.
                let dead = folder.split.is_none()
                    && fill.is_none()
                    && floor.is_none()
                    && klm_is_dead(&klm, texture);
                if dead {
                    floor = Some(DEAD_KLM_FLOOR);
                }
                if fill.is_some() || floor.is_some() {
                    add_stored_fill_klm(&mut klm, texture, faces, fill, floor);
                }
                Some((
                    TextureIr {
                        facts: texture.facts.clone(),
                        ..klm
                    },
                    if dead { None } else { dir },
                    dead,
                ))
            }
            None => {
                warn!(
                    "baked lightmap {}/{file} does not read",
                    folder.source.label()
                );
                None
            }
        };
    }
    let picture = match source {
        Picture::Klm(_) => unreachable!(),
        Picture::Png(file) => folder
            .source
            .read(file)
            .ok_or_else(|| {
                format!(
                    "baked lightmap {}/{file} does not read",
                    folder.source.label()
                )
            })
            .and_then(|bytes| {
                image::load_from_memory(&bytes)
                    .map(image::DynamicImage::into_rgba8)
                    .map_err(|error| {
                        format!(
                            "baked lightmap {}/{file} does not read: {error}",
                            folder.source.label()
                        )
                    })
            }),
        Picture::Stored | Picture::FallBack => crate::stored_fill::backdrop(texture)
            .and_then(|bytes| image::RgbaImage::from_raw(texture.width, texture.height, bytes))
            .ok_or_else(|| {
                format!(
                    "stored lightmap {name} does not decode for the bake in {}",
                    folder.source.label()
                )
            }),
    };
    match picture {
        Ok(mut picture) => {
            let dir = if matches!(source, Picture::Png(_)) {
                (folder.dir_lightmaps.get(&key))
                    .and_then(|file| load_dir_lightmap(&folder.source, file))
            } else {
                None
            };
            if source != Picture::FallBack {
                if let Some(fill) = folder.fills.get(&key) {
                    add_stored_fill(&mut picture, texture, faces, *fill, false);
                }
                if let Some(share) = folder.floors.get(&key) {
                    add_stored_fill(&mut picture, texture, faces, *share, true);
                }
            }
            Some((
                TextureIr {
                    width: picture.width(),
                    height: picture.height(),
                    encoding: asset_odyssey::texture::Encoding::Rgba8,
                    mips: vec![picture.into_raw()],
                    ..texture.clone()
                },
                dir,
                false,
            ))
        }
        Err(why) => {
            warn!("{why}");
            None
        }
    }
}

fn model_cache_key(resolver: &Resolver, name: &str) -> Option<ModelFileKey> {
    let mdl = resolver
        .find(name, ResType::MDL)?
        .location
        .cache_key_with_mtime()?;
    let mdx = match resolver.find(name, ResType::MDX) {
        Some(mdx) => Some(mdx.location.cache_key_with_mtime()?),
        None => None,
    };
    Some((mdl, mdx))
}

fn has_references(node: &fmt_odyssey::mdl::Node) -> bool {
    let own = node.reference.as_ref().is_some_and(|reference| {
        let name = reference.model.trim();
        !name.is_empty() && !name.eq_ignore_ascii_case("null")
    });
    own || node.children.iter().any(has_references)
}

fn attach_references_cached(
    resolver: &Resolver,
    name: &str,
    model: &mut Model,
    chain: &mut Vec<String>,
) {
    let missing = model.attach_references(&mut |referenced| {
        let key = referenced.to_ascii_lowercase();
        if chain.contains(&key) {
            return None;
        }
        chain.push(key);
        let loaded = parsed_under(resolver, referenced, chain);
        chain.pop();
        loaded.unwrap_or_else(|why| {
            warn!("{name}: referenced model {referenced} is not read: {why}");
            None
        })
    });
    for referenced in missing {
        warn!("{name}: its reference node names {referenced}, which is not drawn");
    }
}

pub fn model(resolver: &Resolver, name: &str) -> Result<Option<ModelIr>, String> {
    Ok(model_arc(resolver, name)?.map(|ir| (*ir).clone()))
}

pub(crate) fn model_arc(resolver: &Resolver, name: &str) -> Result<Option<Arc<ModelIr>>, String> {
    let key = model_cache_key(resolver, name);
    let scratch = current_speculative_scratch();
    if let Some(key) = key.as_ref() {
        if let Some(scratch) = scratch.as_ref() {
            let local_hit = scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .model_irs
                .get(key)
                .cloned();
            if let Some(hit) = local_hit {
                return Ok(Some(hit));
            }
            if let Ok(cache) = MODEL_IRS.lock()
                && let Some(hit) = cache.peek(key)
            {
                return Ok(Some(Arc::clone(hit)));
            }
        } else if let Ok(mut cache) = MODEL_IRS.lock()
            && let Some(hit) = cache.get(key)
        {
            return Ok(Some(Arc::clone(hit)));
        }
    }
    let Some(base) = parsed_alone_arc(resolver, name)? else {
        return Ok(None);
    };
    if !has_references(&base.root) {
        let ir = Arc::new(ModelIr::from_model(&base));
        if let Some(key) = key
            && !rules::task_budget::is_tainted_or_cancelled()
        {
            if let Some(scratch) = scratch.as_ref() {
                scratch
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .model_irs
                    .insert(key, Arc::clone(&ir));
            } else {
                if is_speculative_cache_active() {
                    GLOBAL_INSERTS_WHILE_SPECULATIVE.fetch_add(1, Ordering::Relaxed);
                }
                if let Ok(mut cache) = MODEL_IRS.lock() {
                    let bytes = model_ir_byte_size(&ir);
                    cache.insert(key, Arc::clone(&ir), bytes);
                }
            }
        }
        return Ok(Some(ir));
    }
    let mut attached = (*base).clone();
    attach_references_cached(
        resolver,
        name,
        &mut attached,
        &mut vec![name.to_ascii_lowercase()],
    );
    Ok(Some(Arc::new(ModelIr::from_model(&attached))))
}

/// `model`'s own effects (`ModelFx::read`) with what its supermodel
/// chain's clips key on its nodes: a creature's body plays its chain's
/// clips (the welding droid's `weld` is its supermodel's).
/// A supermodel that does not read ends the chain there.
pub fn fx_through_chain(resolver: &Resolver, model: &Model) -> ModelFx {
    (*fx_through_chain_cached(resolver, &model.name, model)).clone()
}

pub(crate) fn fx_through_chain_cached(
    resolver: &Resolver,
    name: &str,
    model: &Model,
) -> Arc<ModelFx> {
    let mut seen = vec![model.name.to_ascii_lowercase()];
    let mut chain_names = Vec::new();
    let mut parents = Vec::new();
    let mut next = model.supermodel.clone();
    while let Some(super_name) = next
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty() && name != "null" && !seen.contains(name))
    {
        let parent = match parsed_arc(resolver, &super_name) {
            Ok(Some(parent)) => parent,
            Ok(None) => break,
            Err(why) => {
                warn!("{}: supermodel {super_name} is not read: {why}", model.name);
                break;
            }
        };
        seen.push(super_name.clone());
        chain_names.push(super_name);
        next = parent.supermodel.clone();
        parents.push(parent);
    }
    let fx_key = model_cache_key(resolver, name).map(|self_key| {
        let parent_keys = chain_names
            .iter()
            .map(|super_name| model_cache_key(resolver, super_name))
            .collect();
        (self_key, parent_keys)
    });
    let scratch = current_speculative_scratch();
    if let Some(key) = fx_key.as_ref() {
        if let Some(scratch) = scratch.as_ref() {
            let local_hit = scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .model_fx
                .get(key)
                .cloned();
            if let Some(hit) = local_hit {
                return hit;
            }
            if let Ok(cache) = MODEL_FX.lock()
                && let Some(hit) = cache.peek(key)
            {
                return Arc::clone(hit);
            }
        } else if let Ok(mut cache) = MODEL_FX.lock()
            && let Some(hit) = cache.get(key)
        {
            return Arc::clone(hit);
        }
    }
    let mut fx = ModelFx::read(model);
    for parent in &parents {
        fx.add_clips(parent, model);
    }
    let arc = Arc::new(fx);
    if let Some(key) = fx_key
        && !rules::task_budget::is_tainted_or_cancelled()
    {
        if let Some(scratch) = scratch.as_ref() {
            scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .model_fx
                .insert(key, Arc::clone(&arc));
        } else {
            if is_speculative_cache_active() {
                GLOBAL_INSERTS_WHILE_SPECULATIVE.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut cache) = MODEL_FX.lock() {
                let bytes = model_fx_byte_size(&arc);
                cache.insert(key, Arc::clone(&arc), bytes);
            }
        }
    }
    arc
}

/// A model's MDL and MDX as parsed, with the models its reference nodes
/// name hung under them (`Model::attach_references`). A reference to a
/// model that is missing, does not read, or refers back to a model it hangs
/// under is left empty, with a warning.
pub fn parsed(resolver: &Resolver, name: &str) -> Result<Option<Model>, String> {
    Ok(parsed_arc(resolver, name)?.map(|model| (*model).clone()))
}

pub(crate) fn parsed_arc(resolver: &Resolver, name: &str) -> Result<Option<Arc<Model>>, String> {
    let Some(base) = parsed_alone_arc(resolver, name)? else {
        return Ok(None);
    };
    if !has_references(&base.root) {
        return Ok(Some(base));
    }
    let mut attached = (*base).clone();
    attach_references_cached(
        resolver,
        name,
        &mut attached,
        &mut vec![name.to_ascii_lowercase()],
    );
    Ok(Some(Arc::new(attached)))
}

/// `parsed` for a model an area places: a room, a door or a placeable. A
/// model that does not read is logged and left out, as a missing one is,
/// so that one broken model does not stop its whole area loading.
fn parsed_or_left_out_arc(resolver: &Resolver, name: &str) -> Option<Arc<Model>> {
    parsed_arc(resolver, name).unwrap_or_else(|why| {
        warn!("{why}; it is left out of the area");
        None
    })
}

/// `parsed`, inside the chain of models (`chain`, lower case) whose
/// reference nodes led to `name`.
fn parsed_under(
    resolver: &Resolver,
    name: &str,
    chain: &mut Vec<String>,
) -> Result<Option<Model>, String> {
    let Some(base) = parsed_alone_arc(resolver, name)? else {
        return Ok(None);
    };
    let mut model = (*base).clone();
    attach_references_cached(resolver, name, &mut model, chain);
    Ok(Some(model))
}

fn parsed_alone_arc(resolver: &Resolver, name: &str) -> Result<Option<Arc<Model>>, String> {
    let key = model_cache_key(resolver, name);
    let scratch = current_speculative_scratch();
    if let Some(key) = key.as_ref() {
        if let Some(scratch) = scratch.as_ref() {
            let local_hit = scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .parsed_models
                .get(key)
                .map(|(m, _)| Arc::clone(m));
            if let Some(hit) = local_hit {
                return Ok(Some(hit));
            }
            if let Ok(cache) = PARSED_MODELS.lock()
                && let Some(hit) = cache.peek(key)
            {
                return Ok(Some(Arc::clone(hit)));
            }
        } else if let Ok(mut cache) = PARSED_MODELS.lock()
            && let Some(hit) = cache.get(key)
        {
            return Ok(Some(Arc::clone(hit)));
        }
    }
    let Some((model, approx_bytes)) = parsed_alone_sized(resolver, name)? else {
        return Ok(None);
    };
    let arc = Arc::new(model);
    if let Some(key) = key
        && !rules::task_budget::is_tainted_or_cancelled()
    {
        if let Some(scratch) = scratch.as_ref() {
            scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .parsed_models
                .insert(key, (Arc::clone(&arc), approx_bytes));
        } else {
            if is_speculative_cache_active() {
                GLOBAL_INSERTS_WHILE_SPECULATIVE.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut cache) = PARSED_MODELS.lock() {
                cache.insert(key, Arc::clone(&arc), approx_bytes);
            }
        }
    }
    Ok(Some(arc))
}

/// A model's MDL and MDX as parsed, its reference nodes left empty, along with
/// an approximate parsed memory size (bytes) for LRU budgeting.
fn parsed_alone_sized(resolver: &Resolver, name: &str) -> Result<Option<(Model, usize)>, String> {
    let Some(found) = resolver.find(name, ResType::MDL) else {
        return Ok(None);
    };
    let mdl = found.location.read().map_err(|error| error.to_string())?;
    let mdx = resolver
        .find(name, ResType::MDX)
        .map(|mdx| mdx.location.read().map_err(|error| error.to_string()))
        .transpose()?
        .unwrap_or_else(Vec::new);
    let approx_bytes = mdl
        .len()
        .saturating_add(mdx.len())
        .saturating_mul(2)
        .max(1024);
    let model = Model::parse(&mdl, &mdx).map_err(|error| format!("{name}.mdl: {error}"))?;
    Ok(Some((model, approx_bytes)))
}

/// Makes the last keys of a model's clip its rest pose: each keyed node
/// moved by its position key (reone's rest + key), its alpha and
/// self-illumination those the clip ends on. A mine whose dome shows is
/// drawn so: its `detect` clip ends with its trigger's dome raised, lit
/// and opaque (`made`).
pub(crate) fn held(model: &mut Model, clip: &str) {
    use fmt_odyssey::mdl::{
        CONTROLLER_ALPHA as ALPHA, CONTROLLER_POSITION as POSITION,
        CONTROLLER_SELF_ILLUM as SELF_ILLUM,
    };
    fn last(node: &fmt_odyssey::mdl::Node, into: &mut BTreeMap<String, Vec<(u32, Vec<f32>)>>) {
        let rows = node.controllers.iter().filter_map(|controller| {
            let columns = usize::from(controller.columns);
            let stride = if controller.bezier {
                columns * 3
            } else {
                columns
            };
            let start = controller.times.len().checked_sub(1)? * stride;
            let row = controller.values.get(start..start + columns)?;
            [POSITION, SELF_ILLUM, ALPHA]
                .contains(&controller.kind)
                .then(|| (controller.kind, row.to_vec()))
        });
        into.entry(node.name.to_ascii_lowercase())
            .or_default()
            .extend(rows);
        for child in &node.children {
            last(child, into);
        }
    }
    fn pose(node: &mut fmt_odyssey::mdl::Node, keys: &BTreeMap<String, Vec<(u32, Vec<f32>)>>) {
        for (kind, row) in keys
            .get(&node.name.to_ascii_lowercase())
            .into_iter()
            .flatten()
        {
            if *kind == POSITION {
                if row.len() == 3 {
                    for (at, by) in node.position.iter_mut().zip(row) {
                        *at += by;
                    }
                }
                continue;
            }
            let rest = fmt_odyssey::mdl::Controller {
                kind: *kind,
                columns: row.len() as u8,
                bezier: false,
                times: vec![0.0],
                values: row.clone(),
            };
            match node.controllers.iter_mut().find(|c| c.kind == *kind) {
                Some(controller) => *controller = rest,
                None => node.controllers.push(rest),
            }
        }
        for child in &mut node.children {
            pose(child, keys);
        }
    }
    let Some(animation) = model
        .animations
        .iter()
        .find(|animation| animation.name.eq_ignore_ascii_case(clip))
    else {
        return;
    };
    let mut keys = BTreeMap::new();
    last(&animation.root, &mut keys);
    pose(&mut model.root, &keys);
}

/// Loads every texture and lightmap the placed models name.
pub fn textures<'m>(
    resolver: &Resolver,
    models: impl IntoIterator<Item = &'m Placed>,
) -> (BTreeMap<String, TextureIr>, Vec<String>) {
    let (textures, missing, _) = textures_with_provenance(resolver, models, Vec::new());
    (textures, missing)
}

/// The textures that only the meshes added by the mods' replacements
/// (`replacement::added_textures`) and the mods' ships name.
fn added_textures(
    area_data: &crate::area_data::AreaData,
    rooms: &[RoomView],
    models: &[Placed],
) -> BTreeMap<String, String> {
    let rooms: BTreeSet<usize> = rooms.iter().filter_map(|room| room.model).collect();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for (index, placed) in models.iter().enumerate() {
        let is_room = rooms.contains(&index);
        for (name, meshes) in crate::replacement::added_textures(area_data, &placed.ir, is_room) {
            let kind = if is_room { "room" } else { "model" };
            let user = format!("{meshes} meshes added to the {kind} {}", placed.ir.name);
            names.entry(name).or_insert(user);
        }
    }
    for (ship, model) in area_data.ships() {
        for name in model.textures() {
            let user = format!("the meshes of the ship {ship}");
            names.entry(name).or_insert(user);
        }
    }
    names
}

/// Loads every texture and lightmap the placed models name, recording physical
/// VFS provenance (`TextureProvenance::Vfs`) at load time without re-probing
/// the VFS (`M3`). The diffuse textures `added` are loaded as well.
pub(crate) fn textures_with_provenance<'m>(
    resolver: &Resolver,
    models: impl IntoIterator<Item = &'m Placed>,
    added: Vec<String>,
) -> (
    BTreeMap<String, TextureIr>,
    Vec<String>,
    BTreeMap<String, crate::vram_pool::TextureProvenance>,
) {
    let mut textures = BTreeMap::new();
    let mut missing = Vec::new();
    let mut provenance: BTreeMap<String, crate::vram_pool::TextureProvenance> = BTreeMap::new();
    let load_many = |names: Vec<String>,
                     textures: &mut BTreeMap<String, TextureIr>,
                     provenance: &mut BTreeMap<String, crate::vram_pool::TextureProvenance>,
                     mut missing: Option<&mut Vec<String>>| {
        let mut seen = BTreeSet::new();
        let mut todo = Vec::new();
        for name in names {
            if textures.contains_key(&name)
                || missing.as_ref().is_some_and(|m| m.contains(&name))
                || !seen.insert(name.clone())
            {
                continue;
            }
            todo.push(name);
        }
        let decoded = par_map(&todo, |name| {
            if rules::task_budget::is_cancelled() {
                return None;
            }
            texture_with_key(resolver, name)
        });
        for (name, tex) in todo.into_iter().zip(decoded) {
            match tex {
                Some((tex, key)) => {
                    if let Some((tex_key, txi_key)) = key {
                        provenance.insert(
                            name.to_ascii_lowercase(),
                            crate::vram_pool::TextureProvenance::Vfs {
                                tex: tex_key,
                                txi: txi_key,
                            },
                        );
                    }
                    textures.insert(name, tex);
                }
                None => {
                    if let Some(missing) = missing.as_deref_mut() {
                        missing.push(name);
                    }
                }
            }
        }
    };
    // A lightsaber's blades are saber meshes the model reader refuses; their
    // texture still gives a blade in a colour JA lacks its colour
    // (`BladeSpec::own`). A blade a mod ships is meshes its hilt grows from
    // nothing (`BladeSpec::meshes`).
    let mut names: Vec<String> = Vec::new();
    let mut diffuse: BTreeSet<String> = added.iter().map(|name| name.to_ascii_lowercase()).collect();
    names.extend(added);
    let mut objects_envmaps = Vec::new();
    for placed in models {
        objects_envmaps.extend(WornEnvMap::name(placed.envmap.as_ref()).cloned());
        names.extend(
            placed
                .ir
                .meshes
                .iter()
                .flat_map(|mesh| [mesh.texture.as_ref(), mesh.lightmap.as_ref()])
                .flatten()
                .cloned(),
        );
        names.extend(placed.ir.saber_textures().map(str::to_string));
        names.extend(
            placed
                .ir
                .folded
                .iter()
                .filter_map(|mesh| mesh.texture.clone()),
        );
        for name in placed
            .ir
            .meshes
            .iter()
            .filter_map(|m| m.texture.as_deref())
            .chain(placed.ir.folded.iter().filter_map(|m| m.texture.as_deref()))
        {
            diffuse.insert(name.to_ascii_lowercase());
        }
    }
    load_many(names, &mut textures, &mut provenance, Some(&mut missing));
    // Env maps the loaded textures' TXI names, and the objects'. A TXI's
    // `DEFAULT` placeholder resolves to the area's default env map at spawn
    // time, not a literal texture named `default`.
    let envmaps: Vec<String> = textures
        .values()
        .filter_map(|texture: &TextureIr| texture.facts.envmap.clone())
        .filter(|name| !name.eq_ignore_ascii_case("default"))
        .chain(objects_envmaps)
        .collect();
    load_many(envmaps, &mut textures, &mut provenance, Some(&mut missing));
    // The bump maps water draws (`crate::surface::water_for_lighting`), including
    // `wateralpha >= 1.0` textures that use the classic bump-ripple path.
    let bumps: Vec<String> = textures
        .values()
        .filter_map(|texture: &TextureIr| {
            crate::surface::water_for_lighting(Some(&texture.facts), false)
                .map(|(_, bump)| bump.to_string())
        })
        .collect();
    load_many(bumps, &mut textures, &mut provenance, Some(&mut missing));
    // Optional bump/normal maps for non-water surfaces.
    let all_bumps: Vec<String> = textures
        .values()
        .filter_map(|tex: &TextureIr| tex.facts.bumpmap.clone())
        .collect();
    load_many(all_bumps.clone(), &mut textures, &mut provenance, None);
    for bump_name in &all_bumps {
        if let Some(bump_tex) = textures.get_mut(bump_name) {
            bump_tex.cache_tangent_normal();
        }
    }
    // The companion maps a mod's override folder holds, each under its own
    // key (`material_maps::companions`).
    let companions: Vec<(String, String)> = diffuse
        .iter()
        .flat_map(|name| crate::material_maps::companions(name))
        .chain(
            diffuse
                .iter()
                .filter(|name| textures.get(*name).is_some_and(|ir| ir.facts.skin))
                .flat_map(|name| {
                    ["_skin", "_sss"].map(|suffix| {
                        (
                            format!("{name}{suffix}"),
                            crate::material_maps::companion_key(name, suffix),
                        )
                    })
                }),
        )
        .filter(|(file, _)| resolver.mod_only_texture(file))
        .collect();
    let decoded = par_map(&companions, |(file, _)| {
        if rules::task_budget::is_cancelled() {
            return None;
        }
        companion_texture(resolver, file, CompanionAlpha::Unread)
    });
    for ((_, key), tex) in companions.into_iter().zip(decoded) {
        if let Some(tex) = tex {
            textures.insert(key, tex);
        }
    }
    crate::material_maps::settle_rm_maps(&mut textures);
    (textures, missing, provenance)
}

/// Incrementally loads into `textures` only the textures referenced by `models`
/// that are not yet in `textures` OR whose lowercase stem appears in
/// `dirty_stems`. Returns the newly loaded/updated keys so callers can replace
/// those GPU images in place without touching or cloning unchanged 4K maps.
pub fn textures_incremental<'m>(
    resolver: &Resolver,
    models: impl IntoIterator<Item = &'m Placed>,
    textures: &mut BTreeMap<String, TextureIr>,
    dirty_stems: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let mut updated_keys = Vec::new();
    let mut missing = Vec::new();
    let load_many = |names: Vec<String>,
                     textures: &mut BTreeMap<String, TextureIr>,
                     mut missing: Option<&mut Vec<String>>,
                     updated: &mut Vec<String>| {
        let mut seen = BTreeSet::new();
        let mut todo = Vec::new();
        for name in names {
            let lower = name.to_ascii_lowercase();
            let dirty = dirty_stems.contains(&lower);
            if (!dirty && textures.contains_key(&name))
                || missing.as_ref().is_some_and(|m| m.contains(&name))
                || !seen.insert(name.clone())
            {
                continue;
            }
            todo.push(name);
        }
        if todo.is_empty() {
            return;
        }
        let decoded = par_map(&todo, |name| {
            if rules::task_budget::is_cancelled() {
                return None;
            }
            texture(resolver, name)
        });
        for (name, tex) in todo.into_iter().zip(decoded) {
            match tex {
                Some(tex) => {
                    updated.push(name.clone());
                    textures.insert(name, tex);
                }
                None => {
                    if let Some(missing) = missing.as_deref_mut() {
                        missing.push(name);
                    }
                }
            }
        }
    };
    let mut names: Vec<String> = Vec::new();
    let mut diffuse: BTreeSet<String> = BTreeSet::new();
    let mut objects_envmaps = Vec::new();
    for placed in models {
        objects_envmaps.extend(WornEnvMap::name(placed.envmap.as_ref()).cloned());
        names.extend(
            placed
                .ir
                .meshes
                .iter()
                .flat_map(|mesh| [mesh.texture.as_ref(), mesh.lightmap.as_ref()])
                .flatten()
                .cloned(),
        );
        names.extend(placed.ir.saber_textures().map(str::to_string));
        names.extend(
            placed
                .ir
                .folded
                .iter()
                .filter_map(|mesh| mesh.texture.clone()),
        );
        for name in placed
            .ir
            .meshes
            .iter()
            .filter_map(|m| m.texture.as_deref())
            .chain(placed.ir.folded.iter().filter_map(|m| m.texture.as_deref()))
        {
            diffuse.insert(name.to_ascii_lowercase());
        }
    }
    load_many(names, textures, Some(&mut missing), &mut updated_keys);
    let envmaps: Vec<String> = textures
        .values()
        .filter_map(|texture: &TextureIr| texture.facts.envmap.clone())
        .filter(|name| !name.eq_ignore_ascii_case("default"))
        .chain(objects_envmaps)
        .collect();
    load_many(envmaps, textures, Some(&mut missing), &mut updated_keys);
    let bumps: Vec<String> = textures
        .values()
        .filter_map(|texture: &TextureIr| {
            crate::surface::water_for_lighting(Some(&texture.facts), false)
                .map(|(_, bump)| bump.to_string())
        })
        .collect();
    load_many(bumps, textures, Some(&mut missing), &mut updated_keys);
    let all_bumps: Vec<String> = textures
        .values()
        .filter_map(|tex: &TextureIr| tex.facts.bumpmap.clone())
        .collect();
    load_many(all_bumps.clone(), textures, None, &mut updated_keys);
    for bump_name in &all_bumps {
        if let Some(bump_tex) = textures.get_mut(bump_name) {
            bump_tex.cache_tangent_normal();
        }
    }
    // Load only missing or dirty companion maps (`_n`, `_rm`, `_h`, `_g`).
    let companions: Vec<(String, String)> = diffuse
        .iter()
        .flat_map(|name| crate::material_maps::companions(name))
        .filter(|(file, key)| {
            let file_lower = file.to_ascii_lowercase();
            let dirty = dirty_stems.contains(&file_lower);
            (dirty || !textures.contains_key(key)) && resolver.mod_only_texture(file)
        })
        .collect();
    if !companions.is_empty() {
        let decoded = par_map(&companions, |(file, _)| {
            if rules::task_budget::is_cancelled() {
                return None;
            }
            companion_texture(resolver, file, CompanionAlpha::Unread)
        });
        for ((_, key), tex) in companions.into_iter().zip(decoded) {
            if let Some(mut tex) = tex {
                crate::material_maps::settle_rm_map(&key, &mut tex);
                updated_keys.push(key.clone());
                textures.insert(key, tex);
            }
        }
    }
    (updated_keys, missing)
}

/// What the scene draws where it names `name`, a texture in its `missing`:
/// per use, as reone and xoreos agree, except where noted.
/// - A lightmap: the mesh without one (a room's diffuse at full
///   brightness, an object lit at runtime).
/// - A diffuse whose mesh's lightmap loads: the lightmap alone (xoreos;
///   reone draws nothing, QUIRKS Q-0133).
/// - Any other diffuse: nothing, the mesh is not drawn.
/// - An env map: none.
/// - A body texture: the body model's own textures (reone, Q-0132).
pub fn stand_in(scene: &LoadedScene, name: &str) -> String {
    let mut uses = BTreeSet::new();
    if scene.missing_body_textures.iter().any(|body| body == name) {
        uses.insert("the body model's own textures");
    }
    for mesh in scene.models.iter().flat_map(|placed| &placed.ir.meshes) {
        if mesh.lightmap.as_deref() == Some(name) {
            uses.insert("no lightmap");
        }
        if mesh.texture.as_deref() == Some(name) {
            let lightmap = mesh.lightmap.as_ref();
            uses.insert(
                if lightmap.is_some_and(|lightmap| scene.textures.contains_key(lightmap)) {
                    "the lightmap alone"
                } else {
                    "nothing (the mesh is not drawn)"
                },
            );
        }
    }
    if scene
        .textures
        .values()
        .any(|texture| texture.facts.envmap.as_deref() == Some(name))
        || (scene.models.iter()).any(|placed| {
            WornEnvMap::name(placed.envmap.as_ref()).map(String::as_str) == Some(name)
        })
    {
        uses.insert("no env map");
    }
    if uses.is_empty() {
        uses.insert("nothing");
    }
    uses.into_iter().collect::<Vec<_>>().join("; ")
}

pub fn load_model(
    discovery: &Discovery,
    game: &str,
    name: &str,
    module: Option<&str>,
) -> Result<LoadedScene, String> {
    load_model_playing(discovery, game, name, module, None, None, None)
}

/// `load_model`, with one clip looping on it: the clip's name, and the
/// model whose chain holds it (the viewed model's own when none). What is
/// drawn over the model is `loose` (`loose_view`).
pub fn load_model_playing(
    discovery: &Discovery,
    game: &str,
    name: &str,
    module: Option<&str>,
    clip_name: Option<(&str, Option<&str>)>,
    loose: Option<crate::loose_view::Loose>,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<LoadedScene, String> {
    let game = game_of(game)?;
    let resolver = match profile.filter(|loaded| loaded.profile.game == game) {
        Some(loaded) => {
            crate::installs::open_with_profile(discovery, game, loaded, None)?.resolver(module)?
        }
        None => resolver(discovery, game, module)?,
    };
    let ir = model(&resolver, name)?.ok_or(format!("{name}.mdl: not found"))?;
    let playing = match clip_name {
        Some((wanted, from)) => {
            let holder = match from {
                Some(from) => model(&resolver, from)?.ok_or(format!("{from}.mdl: not found"))?,
                None => ir.clone(),
            };
            let holder_name = from.unwrap_or(name);
            let found = find_clip(&resolver, &holder, wanted)?.ok_or_else(|| {
                let names: Vec<&str> = holder.animations.iter().map(|a| a.name.as_str()).collect();
                format!(
                    "{wanted}: in no model of {holder_name}'s chain. {holder_name} itself has {} clips: {}",
                    names.len(),
                    names.join(", ")
                )
            })?;
            let gain = crate::model_file::load(&resolver, name).and_then(|s| s.eyelids);
            Some(crate::model_file::lids(&found, &ir, gain))
        }
        None => None,
    };
    let loose = crate::loose_parts::viewed(loose.as_ref(), &mut BTreeMap::new(), &resolver, &ir)?;
    let models = vec![Placed {
        ir,
        offset: [0.0; 3],
        facing: 0.0,
        is_static: false,
        attach: None,
        hook: None,
        hook_local: None,
        clip: playing,
        envmap: None,
        room_glow: false,
    }];
    let (textures, missing) = textures(&resolver, &models);
    Ok(LoadedScene {
        name: name.to_string(),
        models,
        textures,
        missing,
        missing_body_textures: Vec::new(),
        default_envmap: None,
        probes: Default::default(),
        entry: None,
        missing_models: Vec::new(),
        rooms: Vec::new(),
        own_fx: Vec::new(),
        instances: 0,
        creatures: 0,
        creature_refusals: Vec::new(),
        missing_clips: Vec::new(),
        creature_notes: Vec::new(),
        weapons: 0,
        ambient: DEFAULT_AMBIENT,
        fog: None,
        cameras: Vec::new(),
        map: None,
        cutscene_models: BTreeMap::new(),
        stunt_placeables: Default::default(),
        lit: false,
        blades: Vec::new(),
        shown: Vec::new(),
        effects: Effects::default(),
        doors: Vec::new(),
        instance_models: BTreeMap::new(),
        creature_views: Vec::new(),
        arms: BTreeMap::new(),
        loose,
        ..LoadedScene::default()
    })
}

/// The clip named `wanted` (in any letter case) of `ir` or its supermodels.
pub fn find_clip(
    resolver: &Resolver,
    ir: &ModelIr,
    wanted: &str,
) -> Result<Option<Arc<AnimationIr>>, String> {
    let mut cache = BTreeMap::new();
    if let Some(found) = clip(&mut cache, resolver, ir, wanted)? {
        return Ok(Some(found));
    }
    let lower = wanted.to_ascii_lowercase();
    clip(&mut cache, resolver, ir, &lower)
}

pub struct ResolverSource<'a>(pub &'a Resolver);

impl Source for ResolverSource<'_> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.0.find(resref, restype)?.location.read().ok()
    }

    fn lent_script(&self, resref: &str) -> bool {
        vfs::lent::lent_script(self.0, resref)
    }

    fn door_tag_from_git(&self) -> bool {
        self.0.game == vfs::Game::Kotor2
    }

    fn lent_icon_map(&self) -> BTreeMap<u16, u16> {
        self.0.lent_icon_map()
    }

    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        self.0.power_shape_rows()
    }

    fn saber_styles(&self) -> Vec<asset_odyssey::module::StyleRow> {
        self.0
            .saber_styles()
            .iter()
            .map(crate::modules::saber_style_row)
            .collect()
    }

    fn mod_creatures(&self) -> Vec<String> {
        self.0.mod_names.creatures.clone()
    }

    fn mod_scripts(&self) -> Vec<String> {
        self.0.mod_names.scripts.clone()
    }

    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.0.find(resref, restype).is_some()
    }

    fn talk(&self) -> Option<std::sync::Arc<fmt_odyssey::tlk::Tlk>> {
        self.0.talk.get()
    }
}

/// Every room of the module's entry area at its layout position.
/// The archives of the modules that hold a creature's armour and its
/// headgear, when each is a module's own (`fmt_odyssey::module_of`).
pub type Owners<'a> = (Option<&'a Resolver>, Option<&'a Resolver>);

/// The archives of the modules that hold a kept creature's armour, its
/// headgear, and the items in its right and left hands (`Kept::items`),
/// each when it is a module's own.
pub type KeptOwners<'a> = [Option<&'a Resolver>; 4];

/// `ResolverSource`, reading `appearance.2da` and `heads.2da` from the base
/// game archives alone (`Resolver::read_base`). Used as a fallback when a
/// modded `appearance.2da` or `heads.2da` fails to load/parse or points a row
/// at a model absent from the install.
pub(crate) struct BaseAppearanceSource<'a>(pub(crate) ResolverSource<'a>);

impl Source for BaseAppearanceSource<'_> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        if restype == ResType::TWO_DA
            && (resref.eq_ignore_ascii_case("appearance") || resref.eq_ignore_ascii_case("heads"))
            && let Some(bytes) = self.0.0.read_base(resref, restype)
        {
            return Some(bytes);
        }
        self.0.read(resref, restype)
    }
    fn lent_script(&self, resref: &str) -> bool {
        self.0.lent_script(resref)
    }
    fn door_tag_from_git(&self) -> bool {
        self.0.door_tag_from_git()
    }
    fn lent_icon_map(&self) -> BTreeMap<u16, u16> {
        self.0.lent_icon_map()
    }
    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        self.0.power_shapes()
    }
    fn saber_styles(&self) -> Vec<asset_odyssey::module::StyleRow> {
        self.0.saber_styles()
    }
    fn mod_creatures(&self) -> Vec<String> {
        self.0.mod_creatures()
    }
    fn mod_scripts(&self) -> Vec<String> {
        self.0.mod_scripts()
    }
    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.0.exists(resref, restype)
    }
    fn talk(&self) -> Option<std::sync::Arc<fmt_odyssey::tlk::Tlk>> {
        self.0.talk()
    }
}

/// Fills a missing humanoid head on `look` from the base game's `heads.2da`
/// when a modded `heads.2da` failed to load/parse while `appearance.2da`
/// parsed cleanly. Returns the failed table error if fallback was used.
pub(crate) fn fill_fallback_head(
    resolver: &Resolver,
    tables: &mut asset_odyssey::tables::Tables,
    base_tables: &mut asset_odyssey::tables::Tables,
    look: &mut creature::CreatureLook,
) -> Option<asset_odyssey::tables::TableError> {
    if look.head.is_some()
        || !(look.model_type == "B" || look.model_type == "P")
        || !resolver.has_mod_copy("heads", ResType::TWO_DA)
    {
        return None;
    }
    let source = ResolverSource(resolver);
    let err = tables.get_checked(&source, "heads").err()?;
    let appearances = tables.get(&source, "appearance")?;
    let base = BaseAppearanceSource(ResolverSource(resolver));
    let heads = base_tables.get(&base, "heads")?;
    let row = look.appearance as usize;
    let pick = |column: &str| {
        let index = usize::try_from(appearances.int(row, column)?).ok()?;
        Some((heads.resref(index, "head")?, index))
    };
    if let Some((head, head_row)) = pick("normalhead") {
        look.head = Some(head);
        look.head_row = Some(head_row);
        look.backup_head = false;
        return Some(err);
    }
    if let Some((head, head_row)) = pick("backuphead") {
        look.head = Some(head);
        look.head_row = Some(head_row);
        look.backup_head = true;
        return Some(err);
    }
    None
}

/// The scene's source, with one module's own item templates behind it. A
/// party member may wear a module's own armour far from that module (Echoes
/// of the Republic's robe from Sleheyron's palace). Its template is then
/// read from that module, as the original keeps the whole item with the
/// character. Without it the body was drawn bare.
pub(crate) struct OwnItems<'a> {
    pub(crate) scene: &'a dyn Source,
    pub(crate) owner: Option<ResolverSource<'a>>,
}

impl OwnItems<'_> {
    fn owner_for(&self, restype: ResType) -> Option<&ResolverSource<'_>> {
        self.owner.as_ref().filter(|_| restype == ResType::UTI)
    }
}

impl Source for OwnItems<'_> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.scene
            .read(resref, restype)
            .or_else(|| self.owner_for(restype)?.read(resref, restype))
    }

    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.scene.exists(resref, restype)
            || self
                .owner_for(restype)
                .is_some_and(|owner| owner.exists(resref, restype))
    }

    fn lent_script(&self, resref: &str) -> bool {
        self.scene.lent_script(resref)
    }

    fn door_tag_from_git(&self) -> bool {
        self.scene.door_tag_from_git()
    }

    fn talk(&self) -> Option<std::sync::Arc<fmt_odyssey::tlk::Tlk>> {
        self.scene.talk()
    }
}

pub fn load_module(discovery: &Discovery, game: &str, module: &str) -> Result<LoadedScene, String> {
    load_module_with(discovery, game, module, None, None)
}

/// Like [`load_module`], opening the install with `profile` (when matching
/// `game`) and an optional `--bake <folder>` override.
pub fn load_module_with(
    discovery: &Discovery,
    game: &str,
    module: &str,
    profile: Option<&crate::profile::LoadedProfile>,
    bake: Option<&std::path::Path>,
) -> Result<LoadedScene, String> {
    let game = game_of(game)?;
    let install = match profile.filter(|loaded| loaded.profile.game == game) {
        Some(loaded) => crate::installs::open_with_profile(discovery, game, loaded, None)?,
        None => crate::installs::open(discovery, game)?,
    };
    let resolver = install.resolver(Some(module))?;
    let ir = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|refusal| format!("{module}: {refusal:?}"))?;
    let area = ir
        .areas
        .iter()
        .position(|area| area.resref == ir.entry_area)
        .or((!ir.areas.is_empty()).then_some(0))
        .ok_or(format!("{module}: no area"))?;
    module_scene_with(
        &resolver,
        game,
        &ir,
        area,
        Arc::clone(install.level_data()),
        bake,
    )
}

/// The rooms of a module's entry area alone, placed as its scene places
/// them (`module_scene_with`), with the area's remaster data: what `kjk
/// bake-walls` shapes, without loading the rest of the area.
pub struct AreaRooms {
    pub rooms: Vec<RoomView>,
    pub models: Vec<Placed>,
    pub area_data: Arc<crate::area_data::AreaData>,
}

/// The rooms of `module`'s entry area (`AreaRooms`), opening the install
/// with `profile` when it is of `game`.
pub fn module_rooms(
    discovery: &Discovery,
    game: &str,
    module: &str,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<AreaRooms, String> {
    module_rooms_and_walk(discovery, game, module, profile, false).map(|(rooms, _)| rooms)
}

/// `module_rooms`, with the walkable faces, the surfaces' table and the
/// doors and trigger zones the floor shaping reads (`floor_bake`).
pub fn module_floor_rooms(
    discovery: &Discovery,
    game: &str,
    module: &str,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<(AreaRooms, crate::floor_bake::WalkInputs), String> {
    let (rooms, walk) = module_rooms_and_walk(discovery, game, module, profile, true)?;
    Ok((rooms, walk.ok_or("the area's walkable faces did not load")?))
}

/// Everything `hanging_bake::bake_field` needs for `module`: rooms, drawn
/// models, walkable and water faces, room lightmaps (stock, replacement and
/// baked), wall shapes and floor shapes.
pub fn module_hanging_inputs(
    discovery: &Discovery,
    game: &str,
    module: &str,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<crate::hanging_bake::HangingInputs, String> {
    let game = game_of(game)?;
    let install = match profile.filter(|loaded| loaded.profile.game == game) {
        Some(loaded) => crate::installs::open_with_profile(discovery, game, loaded, None)?,
        None => crate::installs::open(discovery, game)?,
    };
    let resolver = install.resolver(Some(module))?;
    let ir = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|refusal| format!("{module}: {refusal:?}"))?;
    let area = ir
        .areas
        .iter()
        .find(|area| area.resref == ir.entry_area)
        .or(ir.areas.first())
        .ok_or(format!("{module}: no area"))?;
    let level_data = install.level_data();
    let area_data = Arc::new(crate::area_data::AreaData::load(level_data, &ir.name));
    let walkable = walkable_surfaces(&resolver);
    let water = DrawnWater::new(&resolver, &area_data);

    let built = par_map(&area.rooms, |room| {
        let parsed = parsed_or_left_out_arc(&resolver, &room.model);
        let ir = parsed.as_ref().map(|parsed| {
            let ir = ModelIr::from_model(parsed);
            let _ = crate::replacement::draw_meshes(&area_data, &ir, true);
            ir
        });
        let floor = floor(&resolver, &room.model, &walkable);
        let water_tris: Vec<[Vec3; 3]> = parsed
            .as_ref()
            .map(|parsed| {
                asset_odyssey::grass::water_faces(parsed, &|tex, falls| water.is_water(tex, falls))
                    .into_iter()
                    .map(|corners| {
                        corners.map(|c| {
                            Vec3::new(
                                c[0] + room.position[0],
                                c[1] + room.position[1],
                                c[2] + room.position[2],
                            )
                        })
                    })
                    .collect()
            })
            .unwrap_or_else(Vec::new);
        (ir, floor, water_tris)
    });

    let mut rooms = Vec::new();
    let mut models = Vec::new();
    let mut walk_faces = Vec::new();
    let mut water_faces = Vec::new();
    for (room, (ir, floor, wtris)) in area.rooms.iter().zip(built) {
        let model = ir.map(|ir| {
            models.push(Placed {
                ir,
                offset: room.position,
                facing: 0.0,
                is_static: true,
                attach: None,
                hook: None,
                hook_local: None,
                clip: None,
                envmap: None,
                room_glow: false,
            });
            models.len() - 1
        });
        let room_floor = floor.unwrap_or_else(|_| Vec::new());
        walk_faces.extend(room_floor.iter().map(|t| t.map(Vec3::from_array)));
        water_faces.extend(wtris);
        rooms.push(RoomView {
            name: room.model.clone(),
            model,
            visible: room.visible.clone(),
            sees_all: false,
            floor: room_floor,
            floor_error: None,
        });
    }

    // Gather diffuse textures to identify transparent/cutout and water meshes,
    // plus room lightmaps (stock, replacement, and baked).
    let mut diffuse_names: BTreeSet<String> = BTreeSet::new();
    for placed in &models {
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(&area_data, &placed.ir, true);
        let parts = replaced.as_deref().unwrap_or(&placed.ir.meshes);
        for part in parts {
            if let Some(t) = &part.texture {
                let lower = t.to_ascii_lowercase();
                if water.is_water(&lower, part.uv_scroll.is_some()) {
                    let to_game =
                        frame * rest.get(part.node).copied().unwrap_or(bevy::math::Mat4::IDENTITY);
                    for tri in part.indices.as_chunks::<3>().0 {
                        let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                        if i0 < part.positions.len()
                            && i1 < part.positions.len()
                            && i2 < part.positions.len()
                        {
                            water_faces.push([
                                to_game.transform_point3(Vec3::from_array(part.positions[i0])),
                                to_game.transform_point3(Vec3::from_array(part.positions[i1])),
                                to_game.transform_point3(Vec3::from_array(part.positions[i2])),
                            ]);
                        }
                    }
                }
                diffuse_names.insert(lower);
            }
        }
    }
    let mut transparent_textures: std::collections::HashSet<String> = Default::default();
    for name in diffuse_names {
        if water.is_water(&name, false) {
            transparent_textures.insert(name);
            continue;
        }
        if let Some(parsed) = resolver.texture(&name) {
            let txi = texture_txi(Some(&parsed), |rt| resolver.read(&name, rt));
            let facts = asset_odyssey::texture::TextureFacts::from_txi(
                txi.as_ref().unwrap_or(&parsed.txi),
                parsed.has_alpha(),
            );
            let cutout_or_blend = facts.blending != asset_odyssey::texture::Blending::Default
                || facts.decal
                || (facts.alpha
                    && facts.alpha_mean != Some(1.0)
                    && facts.envmap.is_none()
                    && facts.bumpmap.is_none());
            if cutout_or_blend {
                transparent_textures.insert(name);
            }
        }
    }

    let mut lm_names = room_lightmaps(&rooms, &models);
    let mut lightmaps: BTreeMap<String, TextureIr> = BTreeMap::new();
    for name in &lm_names {
        if let Some(tex) = texture(&resolver, name) {
            lightmaps.insert(name.clone(), tex);
        }
    }
    for new in new_room_lightmaps(&area_data, &rooms, &models) {
        if !lightmaps.contains_key(&new.name) {
            let stood_for = (new.stands_for.as_deref()).and_then(|name| lightmaps.get(name));
            let picture = new_lightmap_picture(&new, stood_for);
            lightmaps.insert(new.name.clone(), picture);
        }
        lm_names.insert(new.name);
    }
    let bake_candidates =
        candidate_bakes_for(&ir.name, &area.resref, level_data, None, true, false);
    let used = resolve_used_bakes(&resolver, (area, &area_data), bake_candidates);
    let faces = lightmap_faces(&rooms, &models);
    let _ = baked_lightmaps(&used, &area_data, &lm_names, &faces, &mut lightmaps);

    let floor_tex = area_data
        .ground()
        .map_or_else(Vec::new, |g| g.textures);
    let wall_shapes = area_data
        .rock()
        .ok()
        .flatten()
        .and_then(|rock| {
            crate::wall_bake::WallShapes::load(
                area_data.area(),
                &rock,
                &floor_tex,
                &rooms,
                &models,
                &area_data,
                area_data.wall_bake_files(),
            )
        })
        .map(Arc::new);
    let floor_shapes = area_data
        .ground()
        .and_then(|g| {
            let pieces = area_data.ground_pieces_text();
            crate::floor_bake::FloorShapes::load(
                area_data.area(),
                g.shape.as_ref(),
                pieces.as_deref(),
                &g.textures,
                &rooms,
                &models,
                &area_data,
                area_data.floor_bake_file(),
            )
        })
        .map(Arc::new);
    Ok(crate::hanging_bake::HangingInputs {
        rooms,
        models,
        area_data,
        walk_faces,
        water_faces,
        lightmaps,
        transparent_textures,
        wall_shapes,
        floor_shapes,
    })
}

fn module_rooms_and_walk(
    discovery: &Discovery,
    game: &str,
    module: &str,
    profile: Option<&crate::profile::LoadedProfile>,
    want_walk: bool,
) -> Result<(AreaRooms, Option<crate::floor_bake::WalkInputs>), String> {
    let game = game_of(game)?;
    let install = match profile.filter(|loaded| loaded.profile.game == game) {
        Some(loaded) => crate::installs::open_with_profile(discovery, game, loaded, None)?,
        None => crate::installs::open(discovery, game)?,
    };
    let resolver = install.resolver(Some(module))?;
    let ir = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|refusal| format!("{module}: {refusal:?}"))?;
    let area = ir
        .areas
        .iter()
        .find(|area| area.resref == ir.entry_area)
        .or(ir.areas.first())
        .ok_or(format!("{module}: no area"))?;
    let area_data = Arc::new(crate::area_data::AreaData::load(
        install.level_data(),
        &ir.name,
    ));
    let walkable = walkable_surfaces(&resolver);
    let built = par_map(&area.rooms, |room| {
        let ir = parsed_or_left_out_arc(&resolver, &room.model).map(|parsed| {
            let ir = ModelIr::from_model(&parsed);
            let _ = crate::replacement::draw_meshes(&area_data, &ir, true);
            ir
        });
        // The wall shaping cuts the rock by its distance to the walkable
        // ground (`wall_shape::AreaShape::walkable`), as the game's loader
        // gives it.
        let floor = floor(&resolver, &room.model, &walkable);
        (ir, floor)
    });
    let mut rooms = Vec::new();
    let mut models = Vec::new();
    for (room, (ir, floor)) in area.rooms.iter().zip(built) {
        let model = ir.map(|ir| {
            models.push(Placed {
                ir,
                offset: room.position,
                facing: 0.0,
                is_static: true,
                attach: None,
                hook: None,
                hook_local: None,
                clip: None,
                envmap: None,
                room_glow: false,
            });
            models.len() - 1
        });
        rooms.push(RoomView {
            name: room.model.clone(),
            model,
            visible: room.visible.clone(),
            sees_all: false,
            floor: floor.as_ref().cloned().unwrap_or(Vec::new()),
            floor_error: floor.err(),
        });
    }
    let walk = want_walk.then(|| {
        let water = DrawnWater::new(&resolver, &area_data);
        let walks = par_map(&area.rooms, |room| {
            parsed_or_left_out_arc(&resolver, &room.model)
                .map(|parsed| room_walk(&parsed, room, &water))
        });
        crate::floor_bake::WalkInputs {
            faces: walks.into_iter().flatten().flatten().collect(),
            surfaces: Surfaces::read(&ResolverSource(&resolver)),
            gates: area_gates(area),
        }
    });
    Ok((
        AreaRooms {
            rooms,
            models,
            area_data,
        },
        walk,
    ))
}

/// A room model's own clips: its `animloop…` clips in the model's order,
/// and its `scriptloopNN` clips by NN.
fn room_clips(ir: &ModelIr) -> (Vec<Arc<AnimationIr>>, BTreeMap<u8, Arc<AnimationIr>>) {
    let mut loops = Vec::new();
    let mut scripted = BTreeMap::new();
    for clip in &ir.animations {
        let name = clip.name.to_ascii_lowercase();
        if name.starts_with("animloop") {
            loops.push(Arc::new(clip.clone()));
        } else if let Some(n) = name
            .strip_prefix("scriptloop")
            .and_then(|n| n.parse::<u8>().ok())
        {
            scripted.insert(n, Arc::new(clip.clone()));
        }
    }
    (loops, scripted)
}

/// The room meshes of `rooms` that draw with a lightmap, each with that
/// lightmap's name in lower case. A mesh hung under a reference node is not
/// one of them, because the renderer does not light it as a room.
fn lightmapped_meshes<'a>(
    rooms: &'a [RoomView],
    models: &'a [Placed],
) -> impl Iterator<Item = (String, &'a MeshIr)> {
    (rooms.iter())
        .filter_map(|room| models.get(room.model?))
        .flat_map(|placed| placed.ir.meshes.iter())
        .filter(|mesh| !mesh.referenced)
        .filter_map(|mesh| Some((mesh.lightmap.as_deref()?.to_ascii_lowercase(), mesh)))
}

/// The lightmaps, in lower case, that the room meshes of `rooms` draw.
fn room_lightmaps(rooms: &[RoomView], models: &[Placed]) -> BTreeSet<String> {
    lightmapped_meshes(rooms, models)
        .map(|(name, _)| name)
        .collect()
}

/// The triangles that room meshes draw with each lightmap, by the lightmap's
/// name in lower case.
type LightmapFaces = BTreeMap<String, Vec<LightmapFace>>;

/// The `LightmapFaces` of the room meshes of `rooms`.
fn lightmap_faces(rooms: &[RoomView], models: &[Placed]) -> LightmapFaces {
    let mut faces = LightmapFaces::new();
    for (name, mesh) in lightmapped_meshes(rooms, models) {
        let corner = |index: u32| mesh.uv2.get(index as usize).copied().map(Vec2::from_array);
        faces.entry(name).or_default().extend(
            (mesh.indices.as_chunks::<3>().0.iter())
                .filter_map(|&[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?])),
        );
    }
    faces
}

/// The lightmaps that the replacements of `rooms` add and the game files do
/// not have (`replacement::room_new_lightmaps`).
fn new_room_lightmaps(
    area_data: &crate::area_data::AreaData,
    rooms: &[RoomView],
    models: &[Placed],
) -> Vec<crate::replacement::NewLightmap> {
    let mut out: Vec<crate::replacement::NewLightmap> = Vec::new();
    if !area_data.has_replacements() {
        return out;
    }
    for placed in rooms.iter().filter_map(|room| models.get(room.model?)) {
        for new in crate::replacement::room_new_lightmaps(area_data, &placed.ir) {
            if !out.iter().any(|known| known.name == new.name) {
                out.push(new);
            }
        }
    }
    out
}

/// Adds the textures to `textures` that the replacements of `models` draw
/// with and the models' own meshes do not name (`replacement::draw_meshes`),
/// such as the texture of a mesh a replacement adds. `rooms` say which models
/// are rooms.
fn add_replacement_textures(
    resolver: &Resolver,
    (area_data, rooms, models): (&crate::area_data::AreaData, &[RoomView], &[Placed]),
    textures: &mut BTreeMap<String, TextureIr>,
) {
    if !area_data.has_replacements() {
        return;
    }
    let mut names = BTreeSet::new();
    let room_models: BTreeSet<usize> = rooms.iter().filter_map(|room| room.model).collect();
    for (index, placed) in models.iter().enumerate() {
        let is_room = room_models.contains(&index);
        let Some(drawn) = crate::replacement::draw_meshes(area_data, &placed.ir, is_room) else {
            continue;
        };
        let own: BTreeSet<&str> = (placed.ir.meshes.iter())
            .filter_map(|mesh| mesh.texture.as_deref())
            .collect();
        names.extend(
            (drawn.iter())
                .filter_map(|mesh| mesh.texture.as_deref())
                .filter(|name| !own.contains(name) && !textures.contains_key(*name))
                .map(str::to_string),
        );
    }
    for name in names {
        if let Some(texture) = texture(resolver, &name) {
            textures.insert(name, texture);
        }
    }
}

/// The textures that `models`, none of them a room, are drawn with, by name,
/// and the names of the models' own textures that are missing. The
/// replacements that the mods of `area_data` have for `models` are built
/// here, in the loading task, so that the frame that spawns the models finds
/// them built.
pub(crate) fn drawn_textures(
    resolver: &Resolver,
    area_data: &crate::area_data::AreaData,
    models: &[Placed],
) -> (BTreeMap<String, TextureIr>, Vec<String>) {
    let (mut found, missing) = textures(resolver, models);
    add_replacement_textures(resolver, (area_data, &[], models), &mut found);
    (found, missing)
}

/// The stored picture of a new lightmap (`new_room_lightmaps`), in its
/// fallback colour (`NewLightmap::fallback`), which a bake replaces.
/// `stood_for` is the lightmap it stands for, when that is loaded.
fn new_lightmap_picture(
    new: &crate::replacement::NewLightmap,
    stood_for: Option<&TextureIr>,
) -> TextureIr {
    const SIDE: u32 = 4;
    let [r, g, b] = new.fallback(stood_for).map(|v| (v * 255.0).round() as u8);
    TextureIr {
        width: SIDE,
        height: SIDE,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: vec![[r, g, b, 255].repeat((SIDE * SIDE) as usize)],
        cube: false,
        frames: 1,
        facts: Default::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// The scene of `ir`'s area `area`: rooms, doors and placeables, creatures.
pub fn module_scene(
    resolver: &Resolver,
    game: Game,
    ir: &ModuleIr,
    area: usize,
) -> Result<LoadedScene, String> {
    module_scene_with(
        resolver,
        game,
        ir,
        area,
        Arc::new(crate::level_data::LevelData::default()),
        None,
    )
}

/// What an area's grass patches are placed by (`grass_setup`).
struct GrassSetup<'a> {
    /// KOTOR's rules for the area's grass, when it has grass.
    placing: Option<&'a AreaGrass>,
    /// The surfaces grass grows on; none when there is no grass to draw.
    grassy: Vec<bool>,
    /// Each surface's lowercase label, when it is walkable and not water,
    /// which a flora layer that grows on walkable ground
    /// (`flora::Ground::Walk`) chooses its surfaces from.
    walkable: Vec<Option<String>>,
    /// Whether the area draws grass: its texture is in the install and some
    /// surface grows it.
    has_grass: bool,
    /// The area's flora (`flora`), when it has a file.
    flora: Option<crate::flora::Flora>,
    /// A prototype shape asked for in an area without a flora file, for a
    /// test (`grass_blades::density`).
    prototype: bool,
}

impl GrassSetup<'_> {
    /// Whether the area draws shaped grass (`grass_blades`), which chooses
    /// its plants by the walkmesh of every room.
    fn shaped(&self) -> bool {
        self.flora.is_some() || self.prototype
    }
}

/// The grass of `area` without its patches, and what its patches are
/// placed by: KOTOR's grass, the surfaces it grows on, and the area's flora
/// file (`area_data`) or a prototype shape for a test.
fn grass_setup<'a>(
    resolver: &Resolver,
    area: &'a asset_odyssey::module::AreaIr,
    area_data: &crate::area_data::AreaData,
) -> (Option<SceneGrass>, GrassSetup<'a>) {
    let grass = area
        .grass
        .as_ref()
        .map(|grass| SceneGrass::of(resolver, grass, area.weather.wind));
    let surfaces = match &grass {
        Some(drawn) if !drawn.missing_texture => Surfaces::read(&ResolverSource(resolver)),
        _ => None,
    };
    let grassy = surfaces
        .as_ref()
        .map_or_else(Vec::new, |surfaces| surfaces.grass());
    let walkable = surfaces.as_ref().map_or_else(Vec::new, |surfaces| {
        surfaces
            .rows
            .iter()
            .map(|row| {
                (row.walk && !crate::grass_blades::is_water_label(&row.label))
                    .then(|| row.label.to_ascii_lowercase())
            })
            .collect()
    });
    let placing = area.grass.as_ref();
    let has_grass =
        grass.as_ref().is_some_and(|drawn| !drawn.missing_texture) && !grassy.is_empty();
    let flora = has_grass
        .then(|| area_data.flora(crate::grass_blades::setting()))
        .flatten();
    let prototype = has_grass
        && flora.is_none()
        && placing.is_some()
        && crate::grass_blades::density().is_some();
    let setup = GrassSetup {
        placing,
        grassy,
        walkable,
        has_grass,
        flora,
        prototype,
    };
    (grass, setup)
}

/// A room's grass: KOTOR's tufts, the walkmesh's lightmap under them, their
/// ground light, the lightmap of the room's replacement under them, and the
/// shaped grass's tufts (`GrassPatch`).
type RoomGrass = (
    Vec<asset_odyssey::grass::Tuft>,
    Option<String>,
    Vec<[f32; 3]>,
    Option<String>,
    Option<BladeTufts>,
);

/// The grass of `room`, whose model is `parsed` (as `ir`), placed by
/// `setup`; none where nothing grows.
fn room_grass(
    parsed: &Model,
    ir: &ModelIr,
    room: &asset_odyssey::module::RoomIr,
    setup: &GrassSetup,
    area_data: &crate::area_data::AreaData,
) -> Option<RoomGrass> {
    let placing = setup.placing.filter(|_| setup.has_grass)?;
    let faces = asset_odyssey::grass::faces(parsed, &setup.grassy);
    let mut tufts = asset_odyssey::grass::tufts(&faces, placing, room.position);
    let blades = if let Some(flora) = &setup.flora {
        // Each layer's tufts, by KOTOR's rules from the layer's own seed, on
        // the walkmesh's grass faces, on all its walkable faces, or on the
        // drawn ground beside it.
        let (mut blades, mut layer) = (Vec::new(), Vec::new());
        for (index, l) in flora.layers.iter().enumerate() {
            let beside = match &l.ground {
                crate::flora::Ground::Walkmesh => None,
                crate::flora::Ground::Walk { surfaces } => {
                    let wanted: Vec<bool> = setup
                        .walkable
                        .iter()
                        .map(|label| label.as_ref().is_some_and(|l| surfaces.contains(l)))
                        .collect();
                    Some(asset_odyssey::grass::faces(parsed, &wanted))
                }
                crate::flora::Ground::Beside { textures, min_up } => Some(
                    asset_odyssey::grass::ground_faces(parsed, textures, *min_up),
                ),
            };
            let placed = asset_odyssey::grass::denser_tufts(
                beside.as_ref().unwrap_or(&faces),
                placing,
                room.position,
                l.count,
                l.seed,
            );
            layer.extend(std::iter::repeat_n(index as u8, placed.len()));
            blades.extend(placed.into_iter().map(|mut tuft| {
                tuft.size *= l.size;
                tuft
            }));
        }
        Some((blades, layer))
    } else if setup.prototype {
        crate::grass_blades::density().map(|factor| {
            let blades =
                asset_odyssey::grass::denser_tufts(&faces, placing, room.position, factor, 0);
            let layer = vec![0; blades.len()];
            (blades, layer)
        })
    } else {
        None
    };
    let blades = blades.filter(|(b, _)| !b.is_empty());
    if tufts.is_empty() && blades.is_none() {
        return None;
    }
    let lightmap = faces.lightmap;
    // The meshes drawn under the grass, where the walkmesh has no lightmap:
    // the room's replacement (`replacement`), or the room's own when it has
    // none.
    let replaced = lightmap
        .is_none()
        .then(|| crate::replacement::draw_meshes(area_data, ir, true))
        .flatten();
    let drawn: Option<&[asset_odyssey::model::MeshIr]> = lightmap.is_none().then(|| {
        replaced
            .as_deref()
            .map_or(ir.meshes.as_slice(), |meshes| meshes.as_slice())
    });
    let under = drawn.unwrap_or(ir.meshes.as_slice());
    let under_of = |tufts: &[asset_odyssey::grass::Tuft]| {
        crate::grass_load::under_tufts(ir, under, room.position, tufts)
    };
    let under_own = under_of(&tufts);
    let ground = crate::grass_load::ground_light(under, &tufts, &under_own);
    let on_ground = |tufts: &mut [asset_odyssey::grass::Tuft],
                     under: &[Option<crate::grass_load::Under>]| {
        drawn
            .and_then(|drawn| crate::grass_load::ground_lightmap(ir, drawn, room.position, tufts, under))
            .map(|(name, places)| {
                for (tuft, place) in tufts.iter_mut().zip(places) {
                    tuft.lightmap_uv = place;
                }
                name
            })
    };
    let ground_lightmap = on_ground(&mut tufts, &under_own);
    let floor_wanted = setup
        .flora
        .as_ref()
        .is_some_and(|flora| flora.kinds.iter().any(|k| k.floor > 0.0));
    let blades = blades.map(|(mut blades, layer)| {
        let under_blades = under_of(&blades);
        on_ground(&mut blades, &under_blades);
        let floor = if floor_wanted {
            let replaced = crate::replacement::draw_meshes(area_data, ir, true);
            let floor = replaced
                .as_deref()
                .map_or(ir.meshes.as_slice(), |meshes| meshes.as_slice());
            if std::ptr::eq(floor, under) {
                crate::grass_load::ground_texture(floor, &under_blades)
            } else {
                let on_floor =
                    crate::grass_load::under_tufts(ir, floor, room.position, &blades);
                crate::grass_load::ground_texture(floor, &on_floor)
            }
        } else {
            Vec::new()
        };
        BladeTufts {
            ground: crate::grass_load::ground_light(under, &blades, &under_blades),
            tufts: blades,
            fields: Vec::new(),
            layer,
            floor,
        }
    });
    Some((tufts, lightmap, ground, ground_lightmap, blades))
}

/// What the shaped grass takes for drawn water (`asset_odyssey::grass::
/// water_faces`). A texture the area's water map names is water when its
/// role is a body of water, a fall or a puddle. Any other texture is water
/// when its TXI gives it the water fields (an env map, a bump map and
/// `wateralpha`), or when its mesh has a fall's shape and the texture is
/// drawn plain (no additive blending and no decal), as a fall without the
/// water fields is.
struct DrawnWater<'a> {
    resolver: &'a Resolver,
    files: Option<Arc<crate::water_files::WaterFiles>>,
    facts: Mutex<HashMap<String, Option<asset_odyssey::texture::TextureFacts>>>,
}

impl<'a> DrawnWater<'a> {
    fn new(resolver: &'a Resolver, area_data: &crate::area_data::AreaData) -> DrawnWater<'a> {
        DrawnWater {
            resolver,
            files: area_data.water(),
            facts: Mutex::new(HashMap::new()),
        }
    }

    fn is_water(&self, texture: &str, falls: bool) -> bool {
        use crate::water_files::Role;
        if texture.is_empty() || texture == "null" {
            return false;
        }
        if let Some(role) = self
            .files
            .as_deref()
            .and_then(|files| files.role_of(texture))
        {
            return matches!(
                role,
                Role::Sea
                    | Role::Shore
                    | Role::River
                    | Role::Fall
                    | Role::Pool
                    | Role::Puddle
                    | Role::Liquid
            );
        }
        let facts = {
            let mut cache = self
                .facts
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache
                .entry(texture.to_string())
                .or_insert_with(|| {
                    let parsed = self.resolver.texture(texture)?;
                    let txi = texture_txi(Some(&parsed), |restype| {
                        self.resolver.read(texture, restype)
                    });
                    Some(asset_odyssey::texture::TextureFacts::from_txi(
                        txi.as_ref().unwrap_or(&parsed.txi),
                        parsed.has_alpha(),
                    ))
                })
                .clone()
        };
        let fields = facts
            .as_ref()
            .is_some_and(|f| f.envmap.is_some() && f.bumpmap.is_some() && f.water_alpha.is_some());
        let plain = facts
            .as_ref()
            .is_none_or(|f| f.blending == asset_odyssey::texture::Blending::Default && !f.decal);
        fields || (falls && plain)
    }
}

/// The walkable and the drawn water faces of `room`, whose model is
/// `parsed`, in the area's place, which the shaped grass chooses its plants
/// by.
fn room_walk(
    parsed: &Model,
    room: &asset_odyssey::module::RoomIr,
    water: &DrawnWater<'_>,
) -> Vec<(u32, [[f32; 3]; 3])> {
    asset_odyssey::grass::walk_faces(parsed)
        .into_iter()
        .chain(
            asset_odyssey::grass::water_faces(parsed, &|texture, falls| {
                water.is_water(texture, falls)
            })
            .into_iter()
            .map(|corners| (crate::grass_blades::DRAWN_WATER, corners)),
        )
        .map(|(material, corners)| {
            (
                material,
                corners.map(|c| std::array::from_fn(|i| c[i] + room.position[i])),
            )
        })
        .collect()
}

/// Each shaped tuft's place among the area's water, obstacles, paths and
/// gates (`grass_blades::place_fields`), from the walk faces of every room,
/// and the area's flora with it.
fn place_flora(
    resolver: &Resolver,
    area: &asset_odyssey::module::AreaIr,
    drawn: &mut SceneGrass,
    area_walk: &[(u32, [[f32; 3]; 3])],
    trunk_feet: &[Vec2],
    flora: Option<crate::flora::Flora>,
) {
    let surfaces = Surfaces::read(&ResolverSource(resolver));
    let gates = area_gates(area);
    drop_twin_tufts(&mut drawn.patches);
    crate::grass_blades::place_fields(&mut drawn.patches, area_walk, surfaces.as_ref(), &gates, trunk_feet);
    drawn.flora = flora.map(crate::flora::Shared::new);
}

/// Keep the same waterline on a full draw and a flora-only reload.
/// The depth map uses game X and Y, as the tuft positions do.
fn exclude_flooded_tufts(grass: &mut SceneGrass, shapes: Option<&crate::floor_bake::FloorShapes>) {
    let Some(water) = shapes.and_then(|s| s.water.as_ref()) else {
        return;
    };
    let Some(flora) = grass.flora.as_ref() else {
        return;
    };
    if !flora
        .layers
        .iter()
        .any(|layer| layer.max_puddle_m.is_some())
    {
        return;
    }
    let mut skipped = 0usize;
    for patch in &mut grass.patches {
        let Some(blades) = patch.blades.as_mut() else {
            continue;
        };
        for (i, field) in blades.fields.iter_mut().enumerate() {
            let layer = &flora.layers[usize::from(blades.layer[i])];
            if let Some(depth) = layer.max_puddle_m {
                let [x, y, _] = blades.tufts[i].position;
                if !field.submerged
                    && water.flooded(Vec2::new(x, y), layer.puddle_clearance_m, depth.max(0.0))
                {
                    field.submerged = true;
                    skipped += 1;
                }
            }
        }
    }
    if skipped > 0 {
        grass.prepared = None;
        bevy::log::info!("flora: left {skipped} candidate tufts out of baked puddles");
    }
}

/// The feet of the trunks a generator made in room `ir`, placed at
/// `position`, seen from above in game space: their corners within
/// `grass_blades::TRUNK_FOOT_M` of the ground under them, or of the trunk's
/// lowest corner when the generator gave no heights. The flora reads its
/// distance to them (`grass_blades::Fields::trunk`). None when the area is
/// not drawn under a bake (`baked`), as a room's parts apply only there.
fn trunk_feet(
    area_data: &crate::area_data::AreaData,
    ir: &ModelIr,
    position: [f32; 3],
    baked: bool,
) -> Vec<Vec2> {
    let foot = crate::grass_blades::TRUNK_FOOT_M;
    if !baked {
        return Vec::new();
    }
    let Some(trunks) = crate::replacement::generated_trunks(area_data, ir) else {
        return Vec::new();
    };
    let Some(drawn) = crate::replacement::draw_meshes(area_data, ir, true) else {
        return Vec::new();
    };
    let rest = crate::scene::node_rest_transforms(&ir.nodes);
    let mut out = Vec::new();
    for (mesh, trunk) in drawn.iter().zip(trunks.iter()) {
        let Some(trunk) = trunk else {
            continue;
        };
        let to_room = rest.get(mesh.node).copied().unwrap_or(bevy::math::Mat4::IDENTITY);
        let placed: Vec<Vec3> = (mesh.positions.iter())
            .map(|p| to_room.transform_point3(Vec3::from_array(*p)) + Vec3::from_array(position))
            .collect();
        let low = placed.iter().map(|p| p.z).fold(f32::MAX, f32::min);
        for (i, p) in placed.iter().enumerate() {
            if trunk.rise_m.get(i).copied().unwrap_or(p.z - low) <= foot {
                out.push(p.truncate());
            }
        }
    }
    out
}

/// The area's doors and trigger zones, which plants above the hip keep
/// clear of (`grass_blades::Gate`).
fn area_gates(area: &asset_odyssey::module::AreaIr) -> Vec<crate::grass_blades::Gate> {
    area.instances
        .iter()
        .filter_map(|i| match i.kind {
            asset_odyssey::module::Kind::Door => Some(crate::grass_blades::Gate::Door(i.position)),
            asset_odyssey::module::Kind::Trigger if i.geometry.len() >= 3 => {
                Some(crate::grass_blades::Gate::Zone(
                    i.geometry
                        .iter()
                        .map(|g| std::array::from_fn(|k| g[k] + i.position[k]))
                        .collect(),
                ))
            }
            _ => None,
        })
        .collect()
}

/// The area's ground (`ground`): its file and the mask of its layers over
/// the walkmesh `area_walk`, with the flora's `plants` (`grass::standing_plants`),
/// when a mod has a ground file for the area.
fn area_ground(
    resolver: &Resolver,
    area: &asset_odyssey::module::AreaIr,
    area_data: &crate::area_data::AreaData,
    area_walk: &[(u32, [[f32; 3]; 3])],
    floors: &[(String, Vec<[[f32; 3]; 3]>)],
    plants: &[Vec2],
    ground: crate::ground::Ground,
) -> Option<Arc<crate::ground::AreaGround>> {
    let surfaces = Surfaces::read(&ResolverSource(resolver));
    let gates = area_gates(area);
    let drawn = crate::ground::drawn_faces(&ground.textures, floors);
    let (mask, measures) = crate::ground::GroundMask::build_kept(
        &ground,
        area_walk,
        &drawn,
        surfaces.as_ref(),
        &gates,
        plants,
    )?;
    // The roots the floor shape bake placed (`floor_pieces`), when the area
    // has their rules and the bake wrote them.
    let roots = area_data
        .ground_pieces_text()
        .and(area_data.floor_bake_file())
        .map(crate::floor_pieces::placed_file)
        .filter(|file| file.is_file())
        .and_then(|file| {
            crate::floor_pieces::Placed::read(&file)
                .map_err(|why| bevy::log::warn!("floor pieces: {why}"))
                .ok()
        });
    let stamps = area_data.ground_stamps().and_then(|stamps| {
        crate::ground_stamps::StampSet::place(&stamps, &measures, roots.as_ref())
            .map_err(|why| bevy::log::warn!("ground stamps: {why}"))
            .ok()
    });
    drop(measures);
    let surfaces = ground
        .surfaces()
        .map_err(|why| bevy::log::warn!("ground: {why}"))
        .ok()
        .flatten();
    let cover = ground
        .cover()
        .map_err(|why| bevy::log::warn!("ground: {why}"))
        .ok()
        .flatten();
    Some(Arc::new(crate::ground::AreaGround {
        ground,
        mask,
        surfaces,
        cover,
        stamps,
    }))
}

/// Tufts of one layer this close (metres) on every axis are one plant
/// placed twice (`drop_twin_tufts`).
const TWIN_M: f32 = 0.02;

/// A tuft's layer and its place in `TWIN_M` steps.
type TwinCell = (u8, i64, i64, i64);

/// Keeps one of each pair of shaped tufts that stand at the same place in
/// the same layer. A layer places its tufts face by face from each face's
/// corners, so a face that a room's model holds twice (402dxn has 2,576
/// such tufts) grows the same plant twice, drawn twice at the same depth.
/// The copy kept is the one with the brighter ground light.
fn drop_twin_tufts(patches: &mut [GrassPatch]) {
    let cell = |c: f32| (c / TWIN_M).round() as i64;
    let lum = |g: [f32; 3]| 0.299 * g[0] + 0.587 * g[1] + 0.114 * g[2];
    let mut best: bevy::platform::collections::HashMap<TwinCell, (usize, usize, f32)> =
        Default::default();
    best.reserve(
        (patches.iter())
            .filter_map(|patch| patch.blades.as_ref())
            .map(|blades| blades.tufts.len())
            .sum(),
    );
    for (p, patch) in patches.iter().enumerate() {
        let Some(blades) = &patch.blades else {
            continue;
        };
        for (i, tuft) in blades.tufts.iter().enumerate() {
            let [x, y, z] = tuft.position;
            let key = (blades.layer[i], cell(x), cell(y), cell(z));
            let light = lum(blades.ground.get(i).copied().unwrap_or([1.0; 3]));
            let entry = best.entry(key).or_insert((p, i, light));
            if light > entry.2 {
                *entry = (p, i, light);
            }
        }
    }
    let mut kept: Vec<Vec<bool>> = (patches.iter())
        .map(|patch| vec![false; patch.blades.as_ref().map_or(0, |blades| blades.tufts.len())])
        .collect();
    for &(p, i, _) in best.values() {
        kept[p][i] = true;
    }
    let placed: usize = patches
        .iter()
        .filter_map(|patch| patch.blades.as_ref())
        .map(|blades| blades.tufts.len())
        .sum();
    if placed > best.len() {
        bevy::log::info!("flora: {} tufts placed twice left out", placed - best.len());
    }
    for (p, patch) in patches.iter_mut().enumerate() {
        let Some(blades) = &mut patch.blades else {
            continue;
        };
        let keep = &kept[p];
        if keep.iter().all(|k| *k) {
            continue;
        }
        fn filter<T>(items: &mut Vec<T>, keep: &[bool]) {
            if items.len() == keep.len() {
                let mut index = 0;
                items.retain(|_| {
                    index += 1;
                    keep[index - 1]
                });
            }
        }
        filter(&mut blades.tufts, keep);
        filter(&mut blades.ground, keep);
        filter(&mut blades.fields, keep);
        filter(&mut blades.layer, keep);
        filter(&mut blades.floor, keep);
        if blades.tufts.is_empty() {
            patch.blades = None;
        }
    }
}

/// The fast path of a flora file's reload (`area_data::AreaData::reload`):
/// the grass of the loaded area `scene` placed again from its remaster
/// data's flora, with the rest of the scene kept. The grass is drawn again
/// once `grass::FloraRedraw` changes. An area without grass has nothing to
/// place.
pub fn rebuild_flora(scene: &mut LoadedScene) -> Result<(), String> {
    let job = FloraJob::new(scene, Arc::clone(&scene.area_data))?;
    scene.grass = job.run();
    Ok(())
}

/// The placing of an area's plants again, which owns what it reads, so it
/// can run on another thread while the scene keeps drawing. `new` takes it
/// from the loaded scene, and `run` places the plants and makes their
/// shapes. The caller puts the result in `LoadedScene::grass`.
pub struct FloraJob {
    floor_shapes: Option<Arc<crate::floor_bake::FloorShapes>>,
    source: AreaSource,
    area_data: Arc<crate::area_data::AreaData>,
    /// The grass texture and the lightmaps the plants are chosen with.
    textures: BTreeMap<String, TextureIr>,
    /// The names of the textures looked for, found or not.
    looked_for: std::collections::BTreeSet<String>,
    /// Whether the area is drawn under a bake (`LoadedScene::baked`), where
    /// a room's parts apply.
    baked: bool,
}

impl FloraJob {
    /// The job that places `scene`'s plants again from `area_data`.
    pub fn new(
        scene: &LoadedScene,
        area_data: Arc<crate::area_data::AreaData>,
    ) -> Result<FloraJob, String> {
        let source = (scene.area_source.clone())
            .filter(|source| source.area.grass.is_some())
            .ok_or_else(|| format!("{} has no grass", scene.name))?;
        // The textures the grass reads: its own, and the lightmaps of the
        // patches drawn now, which a new flora keeps.
        let (mut textures, mut looked_for) = (BTreeMap::new(), std::collections::BTreeSet::new());
        if let Some(grass) = &scene.grass {
            let names = std::iter::once(&grass.texture).chain(
                grass
                    .patches
                    .iter()
                    .flat_map(|patch| patch.lightmap.iter().chain(patch.ground_lightmap.iter())),
            );
            for name in names {
                looked_for.insert(name.clone());
                if let Some(texture) = scene.textures.get(name) {
                    textures.insert(name.clone(), texture.clone());
                }
            }
        }
        Ok(FloraJob {
            floor_shapes: scene.floor_shapes.clone(),
            source,
            area_data,
            textures,
            looked_for,
            baked: scene.baked,
        })
    }

    /// The area's grass placed again from the job's area data, with its
    /// plants' shapes ready. `None` when the area has no grass.
    pub fn run(&self) -> Option<SceneGrass> {
        let clock = std::time::Instant::now();
        let (resolver, area) = (&self.source.resolver, self.source.area.as_ref());
        let area_data = &self.area_data;
        let (mut grass, mut setup) = grass_setup(resolver, area, area_data);
        bevy::log::info!("flora timing: setup {} ms", clock.elapsed().as_millis());
        if let Some(drawn) = grass.as_mut() {
            let water = DrawnWater::new(resolver, area_data);
            let rooms = par_map(&area.rooms, |room| {
                let parsed = parsed_or_left_out_arc(resolver, &room.model)?;
                let ir = ModelIr::from_model(&parsed);
                let grass = room_grass(&parsed, &ir, room, &setup, area_data);
                let walk = if setup.shaped() {
                    room_walk(&parsed, room, &water)
                } else {
                    Vec::new()
                };
                let feet = trunk_feet(area_data, &ir, room.position, self.baked);
                Some((grass, walk, feet))
            });
            bevy::log::info!(
                "flora timing: rooms {} ms (cumulative)",
                clock.elapsed().as_millis()
            );
            let mut area_walk = Vec::new();
            let mut area_feet = Vec::new();
            for (index, (room, built)) in area.rooms.iter().zip(rooms).enumerate() {
                let Some((grass, walk, feet)) = built else {
                    continue;
                };
                area_walk.extend(walk);
                area_feet.extend(feet);
                if let Some((tufts, lightmap, ground, ground_lightmap, blades)) = grass {
                    drawn.patches.push(GrassPatch {
                        room: index,
                        tufts,
                        lightmap,
                        origin: room.position,
                        ground,
                        ground_lightmap,
                        blades,
                    });
                }
            }
            if setup.shaped() {
                place_flora(resolver, area, drawn, &area_walk, &area_feet, setup.flora.take());
                exclude_flooded_tufts(drawn, self.floor_shapes.as_deref());
            }
            bevy::log::info!(
                "flora timing: placed {} ms (cumulative)",
                clock.elapsed().as_millis()
            );
            // Every texture the plants are chosen with has to be here;
            // otherwise the grass makes the shapes itself.
            let known = std::iter::once(&drawn.texture)
                .chain(
                    drawn
                        .patches
                        .iter()
                        .flat_map(|p| p.lightmap.iter().chain(p.ground_lightmap.iter())),
                )
                .all(|name| self.looked_for.contains(name));
            if drawn.flora.is_some() && known {
                let ready = crate::grass_load::prepare(&self.textures, drawn);
                drawn.prepared = Some(crate::grass_load::Prepared(Arc::new(ready)));
            }
            bevy::log::info!(
                "flora timing: prepared {} ms (cumulative)",
                clock.elapsed().as_millis()
            );
        }
        grass
    }
}

/// The making of an area's ground again (`ground`, `redo`), which owns
/// what it reads, so it can run on another thread while the scene keeps
/// drawing. `new` takes it from the loaded scene, and `run` reads the
/// ground file and makes the ground's mask from the rooms' walk faces and
/// the plants standing now. The caller puts the result in
/// `LoadedScene::ground`.
pub struct GroundJob {
    source: AreaSource,
    area_data: Arc<crate::area_data::AreaData>,
    plants: Vec<Vec2>,
    /// The rooms' upward faces by texture (`ground::floor_faces`), from
    /// which the mask takes the faces its ground's textures draw.
    floors: Vec<(String, Vec<[[f32; 3]; 3]>)>,
}

impl GroundJob {
    /// The job that makes `scene`'s ground again from its area data's ground
    /// file. A scene that is not a module's area has none.
    pub fn new(scene: &LoadedScene) -> Result<GroundJob, String> {
        let source = (scene.area_source.clone())
            .ok_or_else(|| format!("{} is not a module's area", scene.name))?;
        let plants = (scene.grass.as_ref())
            .and_then(|grass| {
                let prepared = grass.prepared.as_ref()?;
                Some(crate::grass_load::standing_plants(grass, &prepared.0))
            })
            .unwrap_or_else(Vec::new);
        Ok(GroundJob {
            source,
            area_data: Arc::clone(&scene.area_data),
            plants,
            floors: crate::ground::floor_faces(&crate::wall_bake::room_meshes(
                &scene.rooms,
                &scene.models,
            )),
        })
    }

    /// The scene's area, which a draw replaces: it tells whether the scene
    /// the job was made from is still drawn.
    pub fn area(&self) -> std::sync::Weak<asset_odyssey::module::AreaIr> {
        Arc::downgrade(&self.source.area)
    }

    /// The area's ground made again, or none when no mod has a ground file
    /// for it. A ground file that does not read, or whose mask does not
    /// build, is an error, so the caller keeps the ground it has.
    pub fn run(&self) -> Result<Option<Arc<crate::ground::AreaGround>>, String> {
        let (resolver, area) = (&self.source.resolver, self.source.area.as_ref());
        let water = DrawnWater::new(resolver, &self.area_data);
        let walks = par_map(&area.rooms, |room| {
            parsed_or_left_out_arc(resolver, &room.model)
                .map(|parsed| room_walk(&parsed, room, &water))
        });
        let area_walk: Vec<(u32, [[f32; 3]; 3])> = walks.into_iter().flatten().flatten().collect();
        let ground = self.area_data.ground().and_then(|g| {
            area_ground(resolver, area, &self.area_data, &area_walk, &self.floors, &self.plants, g)
        });
        if ground.is_none() && self.area_data.has_ground() {
            return Err("the ground file does not read or its mask does not build".into());
        }
        Ok(ground)
    }
}

/// The scene of `ir`'s area `area` using `level_data` and an optional `--bake`
/// folder override (`bake_override`).
pub fn module_scene_with(
    resolver: &Resolver,
    game: Game,
    ir: &ModuleIr,
    area: usize,
    level_data: Arc<crate::level_data::LevelData>,
    bake_override: Option<&std::path::Path>,
) -> Result<LoadedScene, String> {
    let module = ir.name.as_str();
    let area = &ir.areas[area];
    let mut laps = crate::launch_times::Laps::new("kotor stage/scene");
    let area_data = Arc::new(crate::area_data::AreaData::load(&level_data, module));
    // The options' Enhanced Lightmaps and Classic lighting as the load begins.
    let lightmaps = crate::lighting_bakes::next_area();
    let classic = crate::light_mode::classic();
    if !is_speculative_cache_active() {
        crate::lighting_bakes::note_played(game);
    }
    let candidates = candidate_bakes_for(
        module,
        &area.resref,
        &level_data,
        bake_override,
        lightmaps,
        classic,
    );
    let mut used = resolve_used_bakes(resolver, (area, &area_data), candidates);
    let parts = light_parts(&mut used, &area.resref, (&area_data, classic));
    let has_accepted_bake = takes_bake(&used, &area.resref);
    let (lighting_mode, area_baked) = crate::light_mode::resolve_mode(
        crate::light_mode::chosen(),
        classic,
        lightmaps,
        bake_override.is_some(),
        level_data.bake(module).is_some(),
        level_data.has_mod_lights(module),
        has_accepted_bake,
    );
    let dark = dark_unlit(&used, &area.resref, module);
    let indirect = indirect_bake(&used, &area.resref, module);
    let walkable = walkable_surfaces(resolver);
    let mut models = Vec::new();
    let mut missing_models = Vec::new();
    let mut rooms = Vec::new();
    let mut own_fx = Vec::new();
    let without_vis = area.missing.contains(&Missing::Visibility);
    let (mut grass, mut grass_setup) = grass_setup(resolver, area, &area_data);
    let water = DrawnWater::new(resolver, &area_data);
    let room_results = par_map(&area.rooms, |room| {
        if rules::task_budget::is_cancelled() {
            return (None, Vec::new(), None);
        }
        let built = parsed_or_left_out_arc(resolver, &room.model).map(|parsed| {
            let ir = ModelIr::from_model(&parsed);
            let grass_tufts = room_grass(&parsed, &ir, room, &grass_setup, &area_data);
            // Builds the room's replacement off the main thread, so the
            // scene's spawn finds it built.
            let _ = crate::replacement::draw_meshes(&area_data, &ir, true);
            let walk = if grass_setup.shaped() || area_data.has_ground() {
                room_walk(&parsed, room, &water)
            } else {
                Vec::new()
            };
            let fx = ModelFx::read(&parsed);
            let (loops, scripted) = room_clips(&ir);
            let fx_item = (!loops.is_empty() || !scripted.is_empty() || !fx.emitters.is_empty())
                .then(|| (loops, scripted, Arc::new(fx.chunks(resolver)), Arc::new(fx)));
            (ir, grass_tufts, fx_item, walk)
        });
        let (floor_faces, floor_error) = match floor(resolver, &room.model, &walkable) {
            Ok(floor) => (floor, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        (built, floor_faces, floor_error)
    });
    if rules::task_budget::is_cancelled() {
        return Err("cancelled".to_string());
    }
    let mut area_walk: Vec<(u32, [[f32; 3]; 3])> = Vec::new();
    let mut area_feet: Vec<Vec2> = Vec::new();
    for (room, (built, floor_faces, floor_error)) in area.rooms.iter().zip(room_results) {
        let room_idx = rooms.len();
        let index = match built {
            Some((ir, grass_tufts, fx_item, walk)) => {
                area_walk.extend(walk);
                area_feet.extend(trunk_feet(&area_data, &ir, room.position, area_baked));
                if let (Some((tufts, lightmap, ground, ground_lightmap, blades)), Some(drawn)) =
                    (grass_tufts, grass.as_mut())
                {
                    drawn.patches.push(GrassPatch {
                        room: room_idx,
                        tufts,
                        lightmap,
                        origin: room.position,
                        ground,
                        ground_lightmap,
                        blades,
                    });
                }
                if let Some((loops, scripted, chunks, fx)) = fx_item {
                    own_fx.push(OwnFx {
                        model: models.len(),
                        plays: Plays::Room {
                            loops,
                            scripted,
                            room: sim::room_key(&room.model),
                        },
                        chunks,
                        fx,
                    });
                }
                models.push(Placed {
                    ir,
                    offset: room.position,
                    facing: 0.0,
                    is_static: true,
                    attach: None,
                    hook: None,
                    hook_local: None,
                    clip: None,
                    envmap: None,
                    room_glow: false,
                });
                Some(models.len() - 1)
            }
            None => {
                missing_models.push(room.model.clone());
                None
            }
        };
        rooms.push(RoomView {
            name: room.model.clone(),
            model: index,
            visible: room.visible.clone(),
            sees_all: without_vis,
            floor: floor_faces,
            floor_error,
        });
    }
    // A new map's Jedi Academy sky box, which the scene keeps round the
    // camera (`sky_box`). It is not a room: it has no floor, and nothing
    // stands in it.
    let sky = level_data
        .map_provider()
        .and_then(|provider| match provider.sky_of(module) {
            Ok(sky) => sky,
            Err(why) => {
                bevy::log::warn!("the map {module}'s Jedi Academy sky did not build: {why}");
                None
            }
        });
    if let Some(sky) = &sky {
        models.push(Placed {
            ir: sky.model.clone(),
            offset: [0.0; 3],
            facing: 0.0,
            is_static: false,
            attach: None,
            hook: None,
            hook_local: None,
            clip: None,
            envmap: None,
            room_glow: false,
        });
    }
    // The stones, slabs and roots the floor shape bake placed as meshes
    // (`ground_stones`), as one model drawn with the rooms.
    let (stones, stone_model, stone_textures) = match ground_stones(&area_data) {
        Some(built) => (Some(built.stones), Some(built.model), built.textures),
        None => (None, None, Vec::new()),
    };
    if let Some(model) = stone_model {
        models.push(Placed {
            ir: model,
            offset: [0.0; 3],
            facing: 0.0,
            // Lit as an object, by the light probes: a static model takes
            // only the lightmap's light, which the pieces have none of.
            is_static: false,
            attach: None,
            hook: None,
            hook_local: None,
            clip: None,
            envmap: None,
            room_glow: false,
        });
    }
    if grass_setup.shaped()
        && let Some(drawn) = grass.as_mut()
    {
        place_flora(resolver, area, drawn, &area_walk, &area_feet, grass_setup.flora.take());
    }
    laps.lap("rooms");
    // Doors and placeables at their GIT position and bearing (as xoreos places them): doors in their rest pose, placeables posed by
    // their state's clip with their emitters (`own_fx`).
    let mut creatures = CreatureLoad {
        default_envmap: area.default_envmap.clone(),
        ..CreatureLoad::default()
    };
    let loaded = &mut creatures.models;
    let mut instances = 0;
    let mut doors = Vec::new();
    let mut instance_models = BTreeMap::new();
    // Each placeable model's own clips and emitters, read once.
    let mut fx_of: BTreeMap<String, Option<OwnFx>> = BTreeMap::new();
    // Each door model's clips' alpha (a force field fades as it opens).
    let mut door_fx: BTreeMap<String, Arc<ModelFx>> = BTreeMap::new();
    // Which meshes of each placeable model the bake may light, so that they
    // take its light in place of the probes' (`placeable_light::bends`).
    let mut lit_of: BTreeMap<String, Arc<Vec<bool>>> = BTreeMap::new();
    // The model of each placeable with a mesh the bake may light, by its
    // object: its number in the scene, its name and which meshes those are.
    let mut lit: LitPlaceables = BTreeMap::new();
    let check_lit = area_baked && crate::placeable_light::baked_light();
    let mut unique_models: Vec<(String, Kind)> = Vec::new();
    let mut seen_models = BTreeSet::new();
    for instance in &area.instances {
        if let Some(name) = &instance.model
            && seen_models.insert(name.clone())
        {
            unique_models.push((name.clone(), instance.kind));
        }
    }
    let decoded_models = par_map(&unique_models, |(name, kind)| {
        if rules::task_budget::is_cancelled() {
            return (name.clone(), None, None, None, None);
        }
        let parsed = parsed_or_left_out_arc(resolver, name);
        let ir = parsed.as_ref().map(|p| ModelIr::from_model(p));
        let door_fx = (*kind == Kind::Door)
            .then(|| {
                parsed
                    .as_ref()
                    .map(|p| fx_through_chain_cached(resolver, name, p))
            })
            .flatten();
        let placeable_fx = (*kind == Kind::Placeable)
            .then(|| {
                parsed
                    .as_ref()
                    .map(|p| fx_through_chain_cached(resolver, name, p))
                    .map(|fx| {
                        let chunks = Arc::new(fx.chunks(resolver));
                        (fx, chunks)
                    })
            })
            .flatten();
        let lit = (*kind == Kind::Placeable && check_lit)
            .then(|| {
                ir.as_ref()
                    .map(|ir| Arc::new(crate::placeable_light::lit_meshes(ir)))
            })
            .flatten();
        (name.clone(), ir, door_fx, placeable_fx, lit)
    });
    if rules::task_budget::is_cancelled() {
        return Err("cancelled".to_string());
    }
    let mut placeable_fx_parts = BTreeMap::new();
    for (name, ir, dfx, pfx, plit) in decoded_models {
        if let Some(dfx) = dfx {
            door_fx.insert(name.clone(), dfx);
        }
        if let Some(pfx) = pfx {
            placeable_fx_parts.insert(name.clone(), pfx);
        }
        if let Some(plit) = plit {
            lit_of.insert(name.clone(), plit);
        }
        loaded.insert(name, ir);
    }
    // Each placeable model's clips, read once per model. A job looks up a
    // supermodel's clip in `loaded`, keeps a supermodel it had to read in
    // its own map, and those maps join `loaded` once every job is done.
    let fx_entries: Vec<_> = placeable_fx_parts
        .into_iter()
        .filter_map(|(name, (fx, chunks))| {
            loaded.get(&name)?.as_ref()?;
            Some((name, fx, chunks))
        })
        .collect();
    let resolved_fx = session::load_map(&fx_entries, |(name, fx, chunks)| {
        let ir = loaded[name].as_ref().expect("checked above");
        let mut extra = BTreeMap::new();
        let mut lookup = ModelCache::Shared {
            base: loaded,
            extra: &mut extra,
        };
        let clips = crate::placeable_light::clips_in(&mut lookup, resolver, ir);
        let own = (!clips.is_empty() || !fx.emitters.is_empty()).then_some(OwnFx {
            model: 0,
            plays: Plays::Look {
                object: 0,
                placed: sim::look::DEFAULT,
                clips,
            },
            chunks: chunks.clone(),
            fx: fx.clone(),
        });
        (name.clone(), own, extra)
    });
    for (name, own, extra) in resolved_fx {
        for (k, v) in extra {
            loaded.entry(k).or_insert(v);
        }
        fx_of.insert(name, own);
    }
    // Each door model's clips, read once per model in the same way: its
    // two opening and two closing clips, and its busted clip when a door of
    // that model is busted.
    type DoorClips = (
        [Option<Arc<AnimationIr>>; 2],
        [Option<Arc<AnimationIr>>; 2],
        Option<Arc<AnimationIr>>,
    );
    let mut door_models: BTreeMap<String, bool> = BTreeMap::new();
    for instance in &area.instances {
        if instance.kind == Kind::Door
            && let Some(name) = &instance.model
            && loaded.get(name).and_then(Option::as_ref).is_some()
        {
            *door_models.entry(name.clone()).or_insert(false) |= instance.busted;
        }
    }
    let door_models: Vec<(String, bool)> = door_models.into_iter().collect();
    let resolved_doors = session::load_map(&door_models, |(name, need_busted)| {
        let ir = loaded[name].as_ref().expect("checked above");
        let mut extra = BTreeMap::new();
        let mut lookup = ModelCache::Shared {
            base: loaded,
            extra: &mut extra,
        };
        let result = (|| -> Result<DoorClips, String> {
            let opening = [
                clip_in(&mut lookup, resolver, ir, "opening1")?,
                clip_in(&mut lookup, resolver, ir, "opening2")?,
            ];
            let closing = [
                clip_in(&mut lookup, resolver, ir, "closing1")?,
                clip_in(&mut lookup, resolver, ir, "closing2")?,
            ];
            let busted = if *need_busted {
                clip_in(&mut lookup, resolver, ir, "busted")?
            } else {
                None
            };
            Ok((opening, closing, busted))
        })();
        (name.clone(), result, extra)
    });
    let mut door_clips: BTreeMap<String, DoorClips> = BTreeMap::new();
    for (name, result, extra) in resolved_doors {
        for (k, v) in extra {
            loaded.entry(k).or_insert(v);
        }
        door_clips.insert(name, result?);
    }
    for (object, instance) in area.instances.iter().enumerate() {
        let Some(name) = &instance.model else {
            continue;
        };
        if instance.kind == Kind::Placeable
            && let Some(Some(own)) = fx_of.get(name)
        {
            let placed = sim::look::placed(instance.animation_state);
            own_fx.push(own.placed_as(models.len(), (object as u32, placed)));
        }
        if instance.kind == Kind::Door
            && let Some((opening, closing, busted)) = door_clips.get(name)
        {
            doors.push(DoorView {
                object: object as u32,
                model: models.len(),
                opening: opening.clone(),
                closing: closing.clone(),
                busted: if instance.busted {
                    busted.clone()
                } else {
                    None
                },
                fx: door_fx.get(name).cloned(),
            });
        }
        match &loaded[name] {
            Some(ir) => {
                if instance.kind == Kind::Placeable
                    && let Some(meshes) = lit_of
                        .get(name)
                        .filter(|meshes| meshes.iter().any(|lit| *lit))
                {
                    lit.insert(object as u32, (models.len(), name.clone(), meshes.clone()));
                }
                instance_models.insert(object as u32, models.len());
                models.push(Placed {
                    ir: ir.clone(),
                    offset: instance.position,
                    facing: instance.facing,
                    // A template's `Static` says how it is used (not
                    // selectable), not how it is lit: only rooms take the
                    // lightmap alone, so a static placeable with none (a
                    // body laid out by the module) keeps the area's light.
                    is_static: false,
                    attach: None,
                    hook: None,
                    hook_local: None,
                    clip: None,
                    envmap: None,
                    room_glow: false,
                });
                instances += 1;
            }
            None => missing_models.push(name.clone()),
        }
    }
    laps.lap("doors and placeables");
    // Creatures in their rest pose, at their GIT position and bearing:
    // resolve unique templates first, decode their models/FX/cries in parallel,
    // then assemble deterministically from the populated caches.
    let mut unique_creature_models = BTreeSet::new();
    let mut unique_creature_bodies = BTreeSet::new();
    let mut unique_cries = BTreeSet::new();
    for instance in area.instances.iter().filter(|i| i.kind == Kind::Creature) {
        if let Ok(look) = creatures.look(resolver, &instance.template) {
            unique_creature_models.insert(look.body.clone());
            unique_creature_bodies.insert(look.body.clone());
            if let Some(head) = &look.head {
                unique_creature_models.insert(head.clone());
            }
            if let Some(headgear) = &look.headgear {
                unique_creature_models.insert(headgear.clone());
            }
            if let Some(weapon) = &look.right_weapon {
                unique_creature_models.insert(weapon.clone());
            }
            if let Some(weapon) = &look.left_weapon {
                unique_creature_models.insert(weapon.clone());
            }
            if let Some(sound) = &look.death_sound {
                unique_cries.insert(sound.clone());
            }
        }
    }
    let creature_model_names: Vec<String> = unique_creature_models
        .into_iter()
        .filter(|name| !creatures.models.contains_key(name))
        .collect();
    let decoded_creature_models = par_map(&creature_model_names, |name| {
        if rules::task_budget::is_cancelled() {
            return (name.clone(), None, None);
        }
        let ir = model_arc(resolver, name)
            .ok()
            .flatten()
            .map(|arc| (*arc).clone());
        let body_fx = if unique_creature_bodies.contains(name) {
            parsed_arc(resolver, name)
                .ok()
                .flatten()
                .map(|parsed| fx_through_chain_cached(resolver, name, &parsed))
                .filter(|fx| ir.as_ref().is_some_and(|ir| body_has_fx(fx, ir)))
                .map(|fx| OwnFx {
                    model: 0,
                    plays: Plays::Body,
                    chunks: Arc::new(fx.chunks(resolver)),
                    fx,
                })
        } else {
            None
        };
        (name.clone(), ir, body_fx)
    });
    if rules::task_budget::is_cancelled() {
        return Err("cancelled".to_string());
    }
    for (name, ir, body_fx) in decoded_creature_models {
        if unique_creature_bodies.contains(&name) {
            creatures.emitters.entry(name.clone()).or_insert(body_fx);
        }
        creatures.models.entry(name).or_insert(ir);
    }
    // Warm transitive supermodel chains in parallel before pre-warming clips.
    for _ in 0..8 {
        let mut frontier = BTreeSet::new();
        for ir in creatures.models.values().flatten() {
            if let Some(super_name) = ir
                .supermodel
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty() && s != "null" && !creatures.models.contains_key(s))
            {
                frontier.insert(super_name);
            }
        }
        if frontier.is_empty() {
            break;
        }
        let frontier_names: Vec<String> = frontier.into_iter().collect();
        let decoded_supers = par_map(&frontier_names, |name| {
            if rules::task_budget::is_cancelled() {
                return (name.clone(), None);
            }
            (
                name.clone(),
                model_arc(resolver, name)
                    .ok()
                    .flatten()
                    .map(|a| (*a).clone()),
            )
        });
        if rules::task_budget::is_cancelled() {
            return Err("cancelled".to_string());
        }
        for (name, ir) in decoded_supers {
            creatures.models.entry(name).or_insert(ir);
        }
    }
    let cry_names: Vec<String> = unique_cries
        .into_iter()
        .filter(|name| !creatures.cries.contains_key(name))
        .collect();
    let decoded_cries = par_map(&cry_names, |name| {
        if rules::task_budget::is_cancelled() {
            return (name.clone(), None);
        }
        (name.clone(), cry_clip(resolver, name))
    });
    if rules::task_budget::is_cancelled() {
        return Err("cancelled".to_string());
    }
    for (name, clip) in decoded_cries {
        creatures.cries.insert(name, clip);
    }
    let mut seen_acted = BTreeSet::new();
    let mut seen_named = BTreeSet::new();
    let mut clip_jobs = Vec::new();
    for instance in area.instances.iter().filter(|i| i.kind == Kind::Creature) {
        if let Some(Ok(look)) = creatures.looks.get(&instance.template.to_ascii_lowercase()) {
            let creature_type = creature::creature_model(&look.model_type);
            let warm_acted = seen_acted.insert(look.body.clone());
            if seen_named.insert((look.body.clone(), creature_type)) {
                clip_jobs.push((look.body.clone(), creature_type, warm_acted));
            }
        }
    }
    if !clip_jobs.is_empty() {
        let anim_rows = creature::animation_rows(&ResolverSource(resolver));
        let models_ref = &creatures.models;
        let warmed_clips = par_map(&clip_jobs, |(body_name, creature_type, warm_acted)| {
            let Some(Some(body_ir)) = models_ref.get(body_name) else {
                return Ok(None);
            };
            let mut extra = BTreeMap::new();
            let mut lookup = ModelCache::Shared {
                base: models_ref,
                extra: &mut extra,
            };
            let humanoid = asset_ja::rig::is_humanoid(body_ir);
            let mut named_entries = Vec::with_capacity(if humanoid { 3 } else { 6 });
            for (own, shared) in [("cpause1", "pause1"), ("cwalk", "walk"), ("crun", "run")] {
                let found =
                    creature_clip_in(&mut lookup, resolver, body_ir, *creature_type, own, shared)?;
                named_entries.push((own, found));
            }
            if !humanoid {
                for (own, shared) in [
                    ("cdie", "die"),
                    ("cdead", "dead"),
                    ("cgetupdead", "getupdead"),
                ] {
                    let found = creature_clip_in(
                        &mut lookup,
                        resolver,
                        body_ir,
                        *creature_type,
                        own,
                        shared,
                    )?;
                    named_entries.push((own, found));
                }
            }
            let acted = if *warm_acted {
                Some(scripted_clips_in(
                    &mut lookup,
                    resolver,
                    *creature_type,
                    body_ir,
                    &anim_rows,
                )?)
            } else {
                None
            };
            Ok::<_, String>(Some((
                body_name.clone(),
                *creature_type,
                named_entries,
                acted,
            )))
        });
        for entry in warmed_clips {
            if let Some((body_name, creature_type, named_entries, acted)) = entry? {
                for (clip_key, found) in named_entries {
                    creatures
                        .named
                        .insert((body_name.clone(), creature_type, clip_key), found);
                }
                if let Some(acted_clips) = acted {
                    creatures.acted.insert(body_name, acted_clips);
                }
            }
        }
    }
    let mut creature_views = Vec::new();
    for (object, instance) in area
        .instances
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind == Kind::Creature)
    {
        let placed = creatures.place(
            (resolver, game),
            (object as u32, &instance.template),
            (instance.position, instance.facing),
            &mut models,
        )?;
        own_fx.extend(placed.as_ref().and_then(|view| view.fx.clone()));
        creature_views.extend(placed);
    }
    missing_models.append(&mut creatures.missing_models);
    laps.lap("creatures");
    // Lamps placed by hand (built-in and mod `[[lamp]]`, under D23).
    let lamps = crate::lamps::place(resolver, game, module, &level_data, classic, &mut models);
    let added = added_textures(&area_data, &rooms, &models);
    let (mut textures, mut missing, mut tex_provenance) =
        textures_with_provenance(resolver, &models, added.keys().cloned().collect());
    for (name, user) in &added {
        if missing.contains(name) {
            bevy::log::warn!(
                "replacement: no mod and no game file holds the texture `{name}`, so {user} are not drawn"
            );
        }
    }
    if rules::task_budget::is_cancelled() {
        return Err("cancelled".to_string());
    }
    if let Some(default_env) = creatures.default_envmap.as_deref()
        && !textures.contains_key(default_env)
        && textures.values().any(|tex| {
            tex.facts
                .envmap
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("default"))
        })
        && let Some((tex, key)) = texture_with_key(resolver, default_env)
    {
        if let Some((tex_key, txi_key)) = key {
            tex_provenance.insert(
                default_env.to_ascii_lowercase(),
                crate::vram_pool::TextureProvenance::Vfs {
                    tex: tex_key,
                    txi: txi_key,
                },
            );
        }
        textures.insert(default_env.to_string(), tex);
    }
    if let Some(sky) = &sky {
        for name in sky.textures.keys() {
            tex_provenance.remove(&name.to_ascii_lowercase());
        }
        textures.extend(sky.textures.clone());
        missing.retain(|name| !sky.textures.contains_key(name));
    }
    if stones.is_some() {
        textures.extend(stone_textures);
        missing.retain(|name| !crate::ground_stones::GroundStones::is_piece(name));
    }
    for room in &own_fx {
        crate::model_fx::add_textures(resolver, (&room.fx, &room.chunks), &mut textures);
    }
    for name in grass.iter().flat_map(SceneGrass::textures) {
        if !textures.contains_key(name)
            && let Some((texture, key)) = texture_with_key(resolver, name)
        {
            if let Some((tex_key, txi_key)) = key {
                tex_provenance.insert(
                    name.to_ascii_lowercase(),
                    crate::vram_pool::TextureProvenance::Vfs {
                        tex: tex_key,
                        txi: txi_key,
                    },
                );
            }
            textures.insert(name.clone(), texture);
        }
    }
    add_replacement_textures(resolver, (&area_data, &rooms, &models), &mut textures);
    let mut lm_names = room_lightmaps(&rooms, &models);
    for new in new_room_lightmaps(&area_data, &rooms, &models) {
        if !textures.contains_key(&new.name) {
            let stood_for = (new.stands_for.as_deref())
                .and_then(|name| {
                    textures
                        .iter()
                        .find(|(key, _)| key.eq_ignore_ascii_case(name))
                })
                .map(|(_, texture)| texture);
            let picture = new_lightmap_picture(&new, stood_for);
            textures.insert(new.name.clone(), picture);
        }
        lm_names.insert(new.name);
    }
    // A lightmap never repeats. This comes before the bake, which reads the
    // stored lightmaps up to their edges.
    for (name, tex) in &mut textures {
        if lm_names.contains(&name.to_ascii_lowercase()) {
            tex.facts.clamp = true;
        }
    }
    let faces = if used.is_empty() {
        LightmapFaces::new()
    } else {
        lightmap_faces(&rooms, &models)
    };
    let (stored_lightmaps, dead_klms) = baked_lightmaps(&used, &area_data, &lm_names, &faces, &mut textures);
    // Baked lightmaps and directional maps replace stock VFS entries from bake
    // files, so remove any VFS provenance for them (`M3`).
    for lm in stored_lightmaps.keys() {
        tex_provenance.remove(&lm.to_ascii_lowercase());
    }
    tex_provenance.retain(|k, _| !k.ends_with("_dir"));
    let used_bake_sources: Vec<crate::level_data::BakeSource> = used
        .iter()
        .map(|entry| entry.folder.source.clone())
        .collect();
    // An area that asks for its surfaces with no lightmap to be dark
    // (`dark_unlit`) keeps that rule, so it takes no lightmaps for them.
    let unlit = crate::unlit_lightmap::load_for_scene(
        area_baked && !dark,
        &used_bake_sources,
        &area_data,
        &rooms,
        &models,
        &lm_names,
        &mut textures,
        &mut tex_provenance,
    );
    laps.lap("textures");
    // The water belongs to the validated floor bake. It is independent
    // of the mask that will be made from the standing plants below.
    let ground = area_data.ground();
    let floor_shapes = ground.as_ref().and_then(|g| {
        let pieces = area_data.ground_pieces_text();
        let shapes = crate::floor_bake::FloorShapes::load(
            area_data.area(),
            g.shape.as_ref(),
            pieces.as_deref(),
            &g.textures,
            &rooms,
            &models,
            &area_data,
            area_data.floor_bake_file(),
        )?;
        if shapes.baked() {
            bevy::log::info!("{}", shapes.note);
        } else {
            bevy::log::warn!("{}", shapes.note);
        }
        Some(Arc::new(shapes))
    });
    laps.lap("floor shapes");
    // The ground reads where the flora's plants stand, so they are chosen
    // here rather than when the grass is first drawn.
    let mut plants = Vec::new();
    if area_data.has_ground()
        && let Some(drawn) = grass.as_mut()
        && drawn.flora.is_some()
    {
        exclude_flooded_tufts(drawn, floor_shapes.as_deref());
        let ready = drawn.prepared.take().unwrap_or_else(|| {
            crate::grass_load::Prepared(Arc::new(crate::grass_load::prepare(&textures, drawn)))
        });
        plants = crate::grass_load::standing_plants(drawn, &ready.0);
        drawn.prepared = Some(ready);
    }
    // Nothing below reads the tufts, so an area without a ground chooses its
    // plants while the rest is read.
    let mut choosing = None;
    if let Some(mut drawn) = grass.take_if(|g| g.flora.is_some() && g.prepared.is_none()) {
        grass = Some(drawn.without_patches());
        let unprepared = crate::grass_load::Unprepared::of(&textures, &drawn);
        choosing = Some(std::thread::spawn(move || {
            let ready = unprepared.prepare(&drawn);
            drawn.prepared = Some(crate::grass_load::Prepared(Arc::new(ready)));
            drawn
        }));
    }
    let floors = ground.as_ref().map_or_else(Vec::new, |_| {
        crate::ground::floor_faces(&crate::wall_bake::room_meshes(&rooms, &models))
    });
    let ground = ground.and_then(|g| area_ground(resolver, area, &area_data, &area_walk, &floors, &plants, g));
    drop(floors);
    let floor_shapes = floor_shapes.filter(|_| ground.is_some());
    let walls = area_data.walls();
    laps.lap("ground");
    let walls = walls.map(|mut walls| {
        if let Some(own) = Arc::get_mut(&mut walls) {
            let floor = crate::wall_bake::floor_textures(ground.as_deref());
            let drawn = |placed: &Placed| {
                area_baked
                    .then(|| crate::replacement::draw_meshes(&area_data, &placed.ir, true))
                    .flatten()
            };
            own.floor_glow = crate::wall_bake::floor_glow(&floor, &rooms, &models, &drawn);
            own.shapes = crate::wall_bake::WallShapes::load(
                area_data.area(),
                &own.rock,
                &floor,
                &rooms,
                &models,
                &area_data,
                area_data.wall_bake_files(),
            )
            .map(Arc::new);
        }
        walls
    });
    laps.lap("wall shapes");
    let hanging = area_data.hanging_rules().and_then(|rules| {
        crate::hanging_bake::load_bake(
            &rules,
            area_data.hanging_bake_file(),
            &rooms,
            &models,
            &area_data,
            walls.as_deref().and_then(|w| w.shapes.as_deref()),
            floor_shapes.as_deref(),
        )
        .map(Arc::new)
    });
    laps.lap("hanging");
    let stored = Stored {
        resolver,
        lightmaps: &stored_lightmaps,
        dead_klms: &dead_klms,
    };
    let baked = baked_probes((stored, &used), &room_names(&rooms), area_baked);
    let mut probes = crate::light_probes::bake_cached(
        game.key(),
        &area.resref,
        &models,
        &rooms,
        &textures,
        baked.probes,
        baked.hybrid,
    );
    probes.hybrid = baked.hybrid;
    probes.placeables = baked_placeables(
        (stored, &used),
        &area.resref,
        &lit,
        &models,
        &rooms,
        area_baked,
    );
    laps.lap("light probes");
    missing.extend(creatures.missing_body_textures.iter().cloned());
    let ambient_effects = level_data
        .area(module)
        .map_or_else(Vec::new, |area| area.effects.clone());
    let sun = crate::sun::of_area(&level_data, module);
    let sky = scene_sky(
        &area_data,
        &used,
        (baked.suns, parts.filter(|_| area_baked)),
        (area_baked, classic),
    );
    let relight = sky.parts.is_some().then(|| {
        Arc::new(Relight::new(
            (resolver, &area.resref),
            used.clone(),
            (&area_data, &lm_names, &faces),
            &stored_lightmaps,
            (lit, &rooms),
        ))
    });
    let mut scene = LoadedScene {
        game: Some(game),
        loose: None,
        probes: Arc::new(probes),
        sky,
        lightmaps,
        baked: area_baked,
        lighting_mode,
        level_data: Arc::clone(&level_data),
        area_data: Arc::clone(&area_data),
        area_source: Some(AreaSource {
            resolver: resolver.clone(),
            area: Arc::new(area.clone()),
        }),
        dark_unlit: dark,
        indirect_bake: indirect,
        stored_lightmaps,
        relight,
        unlit_lightmaps: unlit.lightmaps,
        unlit_room_meshes: unlit.room_meshes,
        water_sdf: None,
        surroundings: None,
        ground,
        creature_files: Arc::new(crate::creature_file::read_all(area_data.mods())),
        walls,
        floor_shapes,
        hanging,
        look: crate::look_file::Look::drawn(area_data.look(), classic),
        builds: Default::default(),
        default_envmap: creatures.default_envmap,
        camera_styles: session::view_rig::AreaCameraStyles::from_twoda(
            resolver.two_da("camerastyle").as_ref(),
            area.camera_style,
        ),
        missing_body_textures: creatures.missing_body_textures,
        instances,
        creatures: creatures.placed,
        creature_refusals: creatures.refusals,
        missing_clips: creatures.missing_clips,
        creature_notes: creatures.notes,
        weapons: creatures.weapons,
        // As reone has it: the ARE's colour when non-zero.
        ambient: match area.dyn_ambient {
            Some(packed) if packed > 0 => unpack_colour(packed),
            _ => DEFAULT_AMBIENT,
        },
        fog: area.fog.map(|fog| Fog {
            color: unpack_colour(fog.color),
            near: fog.near,
            far: fog.far,
            haze: far_haze(&area_data),
        }),
        cameras: area.cameras.clone(),
        pull_backs: pull_backs(resolver),
        map: area.map,
        cutscene_models: BTreeMap::new(),
        stunt_placeables: Default::default(),
        lit: true,
        blades: Vec::new(),
        shown: Vec::new(),
        effects: Effects::default(),
        doors,
        instance_models,
        lamps,
        sun,
        windowed: false,
        sky_at: None,
        creature_views,
        arms: BTreeMap::new(),
        sound: None,
        name: module.to_string(),
        models,
        textures,
        images: Default::default(),
        missing,
        entry: Some((ir.entry_position, ir.entry_direction)),
        missing_models,
        rooms,
        own_fx,
        grass,
        acoustics: area.rooms.iter().map(|room| room.acoustics).collect(),
        weather: SceneWeather {
            area: area.weather,
            resref: area.resref.clone(),
            dry_rooms: area.rooms.iter().map(|room| room.disable_weather).collect(),
            model: weather_model(resolver, &area.weather)
                .or_else(|| {
                    // KOTOR 1 alone borrows, and only for an area with a
                    // chance of rain or snow. Asked for every area, this
                    // opened KOTOR 2's install at each dry area of both
                    // games, and warned at each one where it is missing.
                    let falls = area.weather.rain != 0 || area.weather.snow != 0;
                    let tsl = (game == Game::Kotor1 && falls).then(lent_weather)??;
                    weather_model(tsl.base().ok()?, &area.weather)
                })
                .map(Arc::new),
            lightning: weather_lightning(resolver, game, &area.weather).map(Arc::new),
        },
        ambient_effects,
    };
    crate::project_props::add_from_level_data(
        &mut scene,
        resolver,
        &level_data,
        module,
        &used_bake_sources,
    );
    // Attach the VFS provenance recorded at read time (zero redundant VFS
    // lookups or loose-file `stat()` calls; synthetic/baked textures stay
    // unpooled so they can never alias VFS assets, `M3`).
    scene.images.adopt_provenance(tex_provenance);
    scene.water_sdf = Some(crate::water_sdf::build_area_water_sdf(&scene));
    laps.lap("water sdf");
    scene.surroundings = crate::surroundings::read_area(
        area_data.surroundings_file(),
        area_data.probes_file(),
        module,
        scene.look.as_deref().map(|look| &look.table),
    );
    laps.lap("surroundings");
    if let Some(stones) = stones {
        scene.builds.insert(Arc::new(stones));
    }
    match area_data.built() {
        Ok(entries) if entries.is_empty() => {}
        Ok(entries) => {
            let built = crate::surface_built::AreaBuilt::load(entries, None);
            let wear = WearMaps::load(&mut scene, resolver);
            scene.builds.insert(Arc::new(wear));
            built.report(crate::material_maps::wear_maps(&scene.textures));
            scene.builds.insert(Arc::new(built));
            laps.lap("built surfaces");
        }
        Err(why) => bevy::log::warn!("built: {why}, so no built material is drawn"),
    }
    crate::area_builds::run(&mut scene, game, &mut laps);
    if let Some(choosing) = choosing {
        scene.grass = Some(
            choosing
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
        );
    }
    laps.lap("plants chosen");
    Ok(scene)
}

/// The light pictures of an area's rooms, by name in lower case, each with
/// the files of its wear map (`material_maps::WEAR_SUFFIX`) as they were
/// when the map was read. A light picture without a wear map has no files.
#[derive(Clone, Default)]
pub struct WearMaps(BTreeMap<String, Vec<crate::surface_walls::PictureStamp>>);

impl WearMaps {
    /// Loads the wear maps of `scene`'s rooms into its textures.
    fn load(scene: &mut LoadedScene, resolver: &Resolver) -> WearMaps {
        let mut lights: BTreeSet<String> = BTreeSet::new();
        for index in scene.rooms.iter().filter_map(|room| room.model) {
            let ir = &scene.models[index].ir;
            let drawn = crate::replacement::draw_meshes(&scene.area_data, ir, true);
            let meshes = drawn.as_ref().map_or(&ir.meshes, |drawn| drawn.as_ref());
            let names = meshes.iter().filter_map(|mesh| mesh.lightmap.as_ref());
            lights.extend(names.map(|name| name.to_ascii_lowercase()));
        }
        let lights: Vec<String> = lights.into_iter().collect();
        read_wear_maps(&mut scene.textures, &lights, resolver);
        let files = |light: &String| scene.area_data.texture_files(&wear_name(light));
        WearMaps(lights.iter().map(|light| (light.clone(), files(light))).collect())
    }

    /// Reads the wear maps of `scene` whose files changed on disk again, and
    /// gives the keys of their textures. A map whose files are gone is taken
    /// out of the scene's textures.
    pub(crate) fn reload(scene: &mut LoadedScene) -> Vec<String> {
        let (Some(held), Some(source)) = (scene.builds.get::<WearMaps>(), &scene.area_source) else {
            return Vec::new();
        };
        let now = scene.area_data.with_files_now();
        let mut fresh = held.clone();
        let mut changed = Vec::new();
        for (light, files) in &mut fresh.0 {
            let found = now.texture_files(&wear_name(light));
            if *files != found {
                *files = found;
                changed.push(light.clone());
            }
        }
        if changed.is_empty() {
            return changed;
        }
        let resolver = now.with_model_files(&source.resolver);
        let keys: Vec<String> = (changed.iter())
            .map(|light| {
                crate::material_maps::companion_key(light, crate::material_maps::WEAR_SUFFIX)
            })
            .collect();
        for key in &keys {
            scene.textures.remove(key);
        }
        changed.retain(|light| !fresh.0[light].is_empty());
        read_wear_maps(&mut scene.textures, &changed, &resolver);
        scene.builds.insert(Arc::new(fresh));
        keys
    }

    /// Whether every file of `paths` belongs to the wear map of one of these
    /// light pictures.
    pub fn hold(&self, paths: &BTreeSet<std::path::PathBuf>) -> bool {
        paths.iter().all(|path| {
            wear_light(path).is_some_and(|light| self.0.contains_key(&light))
        })
    }
}

fn wear_name(light: &str) -> String {
    format!("{light}{}", crate::material_maps::WEAR_SUFFIX)
}

/// The light picture whose wear map the file at `path` would be, by its name
/// alone.
pub fn wear_light(path: &std::path::Path) -> Option<String> {
    let name = path.file_stem()?.to_str()?.to_ascii_lowercase();
    name.strip_suffix(crate::material_maps::WEAR_SUFFIX).map(str::to_string)
}

/// Reads the wear map of each of the light pictures `lights` into `textures`,
/// when a mod's override folder holds it.
fn read_wear_maps(textures: &mut BTreeMap<String, TextureIr>, lights: &[String], resolver: &Resolver) {
    let found: Vec<&String> =
        (lights.iter()).filter(|light| resolver.mod_only_texture(&wear_name(light))).collect();
    let read = par_map(&found, |light| {
        companion_texture(resolver, &wear_name(light), CompanionAlpha::Judged)
    });
    for (light, map) in found.into_iter().zip(read) {
        let Some(mut map) = map else { continue };
        if !map.facts.alpha {
            warn!(
                "wear map {} has no alpha channel, or one that is full everywhere. Its alpha says where edges are worn, so the map is not used",
                wear_name(light)
            );
            continue;
        }
        map.facts.clamp = true;
        let key = crate::material_maps::companion_key(light, crate::material_maps::WEAR_SUFFIX);
        textures.insert(key, map);
    }
}

/// The ground's pieces of `area_data`'s area (`ground_stones`), when it has
/// the rules and the floor shape bake placed some. A placed file or a mesh
/// that does not read is logged, and the area draws without them.
fn ground_stones(area_data: &crate::area_data::AreaData) -> Option<crate::ground_stones::Built> {
    area_data.ground_pieces_text()?;
    let file = crate::floor_pieces::placed_file(area_data.floor_bake_file()?);
    if !file.is_file() {
        bevy::log::warn!(
            "floor pieces: the area has rules for roots and stones but no {}; bake its floor again",
            file.display()
        );
        return None;
    }
    let started = std::time::Instant::now();
    let placed = crate::floor_pieces::Placed::read(&file)
        .map_err(|why| bevy::log::warn!("floor pieces: {why}"))
        .ok()?;
    if placed.piece.is_empty() {
        return None;
    }
    let folder = file.parent()?;
    match crate::ground_stones::build(&placed, folder) {
        Ok(built) => {
            bevy::log::info!(
                "floor pieces: {} pieces of {} meshes, {} triangles, and {} root lines from {} ({:.0} ms)",
                built.stones.pieces,
                built.model.meshes.len(),
                built.stones.triangles,
                placed.root.len(),
                file.display(),
                started.elapsed().as_secs_f64() * 1000.0
            );
            Some(built)
        }
        Err(why) => {
            bevy::log::warn!("floor pieces: {why}");
            None
        }
    }
}

/// A body model wearing `texture` (`appearance.2da`'s, when the install
/// has it): as reone retextures, every body mesh, textured or not (the
/// TSL soldier bodies' torso and arms name none of their own).
pub fn retexture(body: &mut ModelIr, texture: Option<&str>) {
    if let Some(texture) = texture {
        for mesh in &mut body.meshes {
            mesh.texture = Some(texture.to_string());
        }
    }
}

/// A head model wearing `texture` (`creature::CreatureLook::head_texture`)
/// on every mesh that has a texture, as the executables replace a head's
/// texture for its alignment.
pub fn retexture_head(head: &mut ModelIr, texture: Option<&str>) {
    if let Some(texture) = texture {
        for mesh in head.meshes.iter_mut().filter(|mesh| mesh.texture.is_some()) {
            mesh.texture = Some(texture.to_string());
        }
    }
}

#[cfg(feature = "probes")]
pub mod bake_probes;
#[cfg(feature = "probes")]
pub mod kept_probes;
#[cfg(feature = "probes")]
pub mod undrawn_probes;

/// How a creature of alignment `good_evil` (none known: neutral) is dressed
/// in `game` (`alignment_look`).
pub(crate) fn aligned_of(game: Game, good_evil: Option<u8>) -> creature::Aligned {
    crate::alignment_look::in_game(game, good_evil.unwrap_or(sim::combat::sheet::NEUTRAL))
}

/// What the party table keeps of a companion made from a template that no
/// module of the session ships (`sim::Level::template`). KOTOR keeps the
/// whole creature in its party table, so a module that lacks the template
/// still draws it. Dark side Bastila is one: her template is the Temple
/// Summit's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// Its `appearance.2da` row.
    pub appearance: u32,
    /// The items its template equips on its body and its head (UTI
    /// resrefs).
    pub armour: Option<String>,
    pub headgear: Option<String>,
    /// The items its template holds in its right and left hands.
    pub weapons: [Option<String>; 2],
    /// Its alignment as the party table keeps it.
    pub good_evil: Option<u8>,
}

impl Kept {
    /// What `facts` (a creature's) keep of its look; `None` for one that
    /// names no `appearance.2da` row.
    pub fn of(facts: &sim::module::ObjectData) -> Option<Kept> {
        use sim::inventory::slots;
        let worn = |slot| {
            facts
                .inventory
                .iter()
                .find(|held| held.slot == Some(slot))
                .map(|held| held.template.to_ascii_lowercase())
        };
        Some(Kept {
            appearance: u32::from(facts.body?.appearance),
            armour: worn(slots::BODY),
            headgear: worn(slots::HEAD),
            weapons: [worn(slots::RIGHT_WEAPON), worn(slots::LEFT_WEAPON)],
            good_evil: facts.sheet.map(|sheet| sheet.good_evil),
        })
    }

    /// Its armour, its headgear, and the items in its right and left hands,
    /// in that order (`KeptOwners` follows the same order).
    pub fn items(&self) -> [Option<&str>; 4] {
        let [right, left] = &self.weapons;
        [&self.armour, &self.headgear, right, left].map(Option::as_deref)
    }
}

/// What placing creatures reads once and reports: every model read (by
/// name; `None` where the install lacks it), each template's look and each
/// humanoid body's scripted clips, and what was placed, refused or missing.
#[derive(Default)]
pub struct CreatureLoad {
    pub models: BTreeMap<String, Option<ModelIr>>,
    looks: BTreeMap<String, Result<creature::CreatureLook, creature::CreatureRefusal>>,
    /// The tables the looks read, read once.
    tables: asset_odyssey::tables::Tables,
    /// Base-game `appearance.2da` / `heads.2da` cache for fallback when a
    /// modded `appearance.2da` fails to load or references a model absent from
    /// the install.
    base_tables: asset_odyssey::tables::Tables,
    /// Whether fallback to base `appearance.2da` / `heads.2da` has already
    /// been logged for this `CreatureLoad`.
    base_appearance_warned: bool,
    base_heads_warned: bool,
    /// Each body's named clips (by body, whether it is a creature type,
    /// and the creature clip's name), looked up once.
    named: BTreeMap<(String, bool, &'static str), Option<Arc<AnimationIr>>>,
    acted: BTreeMap<String, Vec<(u16, Arc<AnimationIr>)>>,
    /// The robe and cape solvers made for the bodies (`loose_parts::worn`).
    loose: crate::loose_parts::Wearables,
    /// Each body's emitters (`None`: it has none), read once.
    emitters: BTreeMap<String, Option<OwnFx>>,
    /// Death lines' clips by sound, read once (`None`: not in the install).
    cries: BTreeMap<String, Option<audio::Clip>>,
    /// Creatures placed, and the weapons placed in their hands.
    pub placed: usize,
    pub weapons: usize,
    /// Templates whose look did not resolve, bodies with no idle whose
    /// supermodel chain is broken, models the install lacks.
    pub refusals: Vec<String>,
    pub missing_clips: Vec<String>,
    pub missing_models: Vec<String>,
    /// Body textures `appearance.2da` names that the install lacks: those
    /// bodies keep their model's own textures.
    pub missing_body_textures: Vec<String>,
    /// One line per creature: models and hook positions (for checking).
    pub notes: Vec<String>,
    /// The area's `DefaultEnvMap` (`creature::EnvMap::AreaDefault`).
    pub default_envmap: Option<String>,
}

/// Modular character specification for `kjk-studio character` preview mode.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharacterPreviewSpec {
    /// Base `appearance.2da` row (default canonical mannequin if `None`).
    pub appearance: Option<u32>,
    /// Direct body model override (`.mdl` resref) replacing the appearance row's body.
    pub body: Option<String>,
    /// Direct body texture override resref.
    pub body_tex: Option<String>,
    /// Head override: either a numeric `heads.2da` row or a direct `.mdl` resref.
    pub head: Option<String>,
    /// Direct head texture override resref.
    pub head_tex: Option<String>,
    /// Body armor/robe override: either a `.uti` resref or a direct body `.mdl` resref.
    pub armor: Option<String>,
    /// Headgear override (`gogglehook`): either a `.uti` resref or a direct `.mdl` resref.
    pub headgear: Option<String>,
    /// Right-hand weapon (`rhand`): either a `.uti` resref or a direct `.mdl` resref.
    pub rhand: Option<String>,
    /// Left-hand weapon (`lhand`): either a `.uti` resref or a direct `.mdl` resref.
    pub lhand: Option<String>,
    /// Extra arbitrary `(hook_node_name, mdl_resref)` attachments on body or head.
    pub custom_hooks: Vec<(String, String)>,
    /// Optional explicit clip name (e.g. `pause1`, `walk`, `tlknorm`, `rest`).
    pub clip: Option<String>,
}

impl CreatureLoad {
    /// Resolves and places a modular character for `kjk-studio character`
    /// preview mode using the exact retail `appearance.2da` / `heads.2da` /
    /// `UTI` / hook-attachment pipeline, plus direct `.mdl`/texture overrides
    /// and arbitrary custom hooks.
    pub fn place_character_preview(
        &mut self,
        (resolver, game): (&Resolver, Game),
        spec: &CharacterPreviewSpec,
        (position, facing): ([f32; 3], f32),
        models: &mut Vec<Placed>,
    ) -> Result<Option<CreatureView>, String> {
        let source = ResolverSource(resolver);
        let appearance = spec.appearance.unwrap_or(match game {
            Game::Kotor2 => 134,
            _ => 177,
        });
        let armor_uti = spec
            .armor
            .as_deref()
            .filter(|a| resolver.find(a, ResType::UTI).is_some())
            .map(str::to_string);
        let mut look = match creature::resolve_dressed(
            &source,
            appearance,
            armor_uti.clone(),
            if armor_uti.is_some() {
                creature::Dressing::Changed
            } else {
                creature::Dressing::AsMade
            },
            &mut self.tables,
        ) {
            Ok(look) => look,
            Err(refusal) => {
                if let Some(body) = spec.body.as_deref().or(spec.armor.as_deref()) {
                    creature::CreatureLook {
                        appearance,
                        model_type: "B".to_string(),
                        armour: None,
                        body: body.to_ascii_lowercase(),
                        body_texture: spec.body_tex.as_deref().map(str::to_ascii_lowercase),
                        missing_body_texture: None,
                        bodyvar_disagrees: None,
                        backup_head: false,
                        head: None,
                        head_row: None,
                        head_texture: None,
                        headgear: None,
                        right_weapon: None,
                        left_weapon: None,
                        weapon_sabers: [None, None],
                        envmap: creature::EnvMap::AreaDefault,
                        sound_set: None,
                        death_sound: None,
                        letter: 'a',
                        armoured: false,
                        good_evil: None,
                        hologram: false,
                    }
                } else {
                    return Err(format!("appearance {appearance}: {refusal:?}"));
                }
            }
        };
        if let Some(armor) = spec.armor.as_deref()
            && armor_uti.is_none()
        {
            look.body = armor.to_ascii_lowercase();
            if spec.body_tex.is_none() {
                look.body_texture = None;
            }
        }
        if let Some(body) = spec.body.as_deref() {
            look.body = body.to_ascii_lowercase();
            if spec.body_tex.is_none() {
                look.body_texture = None;
            }
        }
        if let Some(body_tex) = spec.body_tex.as_deref() {
            look.body_texture = Some(body_tex.to_ascii_lowercase());
        }
        if let Some(head_spec) = spec.head.as_deref() {
            if let Ok(row) = head_spec.parse::<usize>() {
                look.head = self
                    .tables
                    .get(&source, "heads")
                    .and_then(|heads| heads.resref(row, "head"));
                look.head_row = Some(row);
            } else {
                look.head = Some(head_spec.to_ascii_lowercase());
                look.head_row = None;
            }
        }
        if let Some(head_tex) = spec.head_tex.as_deref() {
            look.head_texture = Some(head_tex.to_ascii_lowercase());
        }
        if let Some(hg) = spec.headgear.as_deref() {
            look.headgear = if resolver.find(hg, ResType::UTI).is_some() {
                worn_model(None, &source, &mut self.tables, hg)
            } else {
                Some(hg.to_ascii_lowercase())
            };
        }
        let resolve_weapon = |item: &str, tables: &mut asset_odyssey::tables::Tables| {
            if resolver.find(item, ResType::UTI).is_some() {
                (
                    creature::item_model_with(&source, item, tables),
                    creature::lightsaber(&source, item, tables),
                )
            } else {
                (Some(item.to_ascii_lowercase()), None)
            }
        };
        if let Some(rh) = spec.rhand.as_deref() {
            let (m, s) = resolve_weapon(rh, &mut self.tables);
            look.right_weapon = m;
            look.weapon_sabers[0] = s;
        }
        if let Some(lh) = spec.lhand.as_deref() {
            let (m, s) = resolve_weapon(lh, &mut self.tables);
            look.left_weapon = m;
            look.weapon_sabers[1] = s;
        }
        let start_idx = models.len();
        let name = format!("preview:{appearance}");
        let view = self.place_look(
            resolver,
            (
                0,
                &name,
                look,
                aligned_of(game, None),
                creature::Dressing::Changed,
            ),
            (position, facing),
            models,
        )?;
        if let Some(ref view) = view {
            let head_idx = crate::face::hung_head(models, view.body);
            for (hook_name, mdl_name) in &spec.custom_hooks {
                let target = [Some(view.body), head_idx]
                    .into_iter()
                    .flatten()
                    .find_map(|idx| {
                        let node = models[idx].ir.node_index(hook_name)?;
                        Some((idx, node))
                    });
                if let Some((parent_idx, node_idx)) = target {
                    if let Some(ir) = cached(&mut self.models, resolver, mdl_name)? {
                        let on = &models[parent_idx];
                        models.push(Placed {
                            hook: Some((parent_idx, node_idx)),
                            facing: on.facing,
                            ..Placed::at(ir, on.offset)
                        });
                    } else {
                        self.missing_models.push(mdl_name.clone());
                    }
                }
            }
            if let Some(clip_name) = spec.clip.as_deref() {
                if clip_name.eq_ignore_ascii_case("rest") {
                    for placed in &mut models[start_idx..] {
                        placed.clip = None;
                    }
                } else {
                    let chosen =
                        clip(&mut self.models, resolver, &models[view.body].ir, clip_name)?;
                    if let Some(chosen) = chosen {
                        models[view.body].clip = Some(Arc::clone(&chosen));
                        if let Some(head_i) = head_idx {
                            let head_ir = &models[head_i].ir;
                            let head_clip = crate::model_file::lids(
                                &held_at_rest(&chosen, view.head_rigid.rest_turns.as_deref()),
                                head_ir,
                                view.head_rigid.lids,
                            );
                            models[head_i].clip = Some(head_clip);
                        }
                    }
                }
            }
        }
        Ok(view)
    }

    fn should_fallback_appearance(
        resolver: &Resolver,
        refusal: &creature::CreatureRefusal,
    ) -> bool {
        matches!(
            refusal,
            creature::CreatureRefusal::BadAppearanceTable(_)
                | creature::CreatureRefusal::NoAppearanceTable
        ) && resolver.has_mod_copy("appearance", ResType::TWO_DA)
    }

    fn warn_base_appearance(&mut self, refusal: &creature::CreatureRefusal) {
        if !self.base_appearance_warned {
            self.base_appearance_warned = true;
            warn!(
                "modded appearance.2da did not load ({refusal:?}); falling back to base appearance.2da for character rendering"
            );
        }
    }

    fn resolve_head_fallback(&mut self, resolver: &Resolver, look: &mut creature::CreatureLook) {
        if let Some(err) =
            fill_fallback_head(resolver, &mut self.tables, &mut self.base_tables, look)
            && !self.base_heads_warned
        {
            self.base_heads_warned = true;
            warn!(
                "modded heads.2da did not load ({err}); falling back to base heads.2da for character rendering"
            );
        }
    }

    /// `template`'s look, read the first time.
    fn look(
        &mut self,
        resolver: &Resolver,
        template: &str,
    ) -> &Result<creature::CreatureLook, creature::CreatureRefusal> {
        let key = template.to_ascii_lowercase();
        if !self.looks.contains_key(&key) {
            let source = ResolverSource(resolver);
            let mut result = creature::resolve_with(&source, template, &mut self.tables);
            if let Err(refusal) = &result
                && Self::should_fallback_appearance(resolver, refusal)
            {
                let base = BaseAppearanceSource(ResolverSource(resolver));
                if let Ok(fallback) = creature::resolve_with(&base, template, &mut self.base_tables)
                {
                    self.warn_base_appearance(refusal);
                    result = Ok(fallback);
                }
            } else if let Ok(look) = &mut result {
                self.resolve_head_fallback(resolver, look);
            }
            self.looks.insert(key.clone(), result);
        }
        self.looks.get(&key).expect("just inserted")
    }

    /// How many refusals and missing models are noted so far: what
    /// `why_not_drawn` reads past.
    pub fn noted(&self) -> (usize, usize) {
        (self.refusals.len(), self.missing_models.len())
    }

    /// Why a creature placed since `noted` gave `since` was not drawn: its
    /// look's refusal (an `appearance.2da` row the install lacks, or one
    /// naming no body), or the body model the install lacks.
    pub fn why_not_drawn(&self, (refusals, models): (usize, usize)) -> String {
        let refused = self.refusals.get(refusals..).and_then(<[String]>::last);
        let missing = self.missing_models.get(models..).and_then(<[String]>::last);
        match (refused, missing) {
            (Some(refusal), _) => format!("refused, {refusal}"),
            (None, Some(model)) => format!("no model {model}"),
            (None, None) => "no body".to_string(),
        }
    }

    /// Whether `resolver` has `template` (a module's own creatures are in
    /// its archives only).
    pub fn has(&mut self, resolver: &Resolver, template: &str) -> bool {
        !matches!(
            self.look(resolver, template),
            Err(creature::CreatureRefusal::NoTemplate(_))
        )
    }

    /// Creature `object` of `template`, standing at `position` with the
    /// bearing `facing`, in its rest pose: its body (with its body texture),
    /// its head at the body's `headhook`, and its weapons in its hands,
    /// pushed onto `models`. How the views animate it, or `None` when its
    /// look does not resolve or its body is missing.
    pub fn place(
        &mut self,
        (resolver, game): (&Resolver, Game),
        (object, template): (u32, &str),
        (position, facing): ([f32; 3], f32),
        models: &mut Vec<Placed>,
    ) -> Result<Option<CreatureView>, String> {
        let look = match self.look(resolver, template).clone() {
            Ok(look) => look,
            Err(refusal) => {
                self.refusals.push(format!("{template}: {refusal:?}"));
                return Ok(None);
            }
        };
        let aligned = aligned_of(game, look.good_evil);
        self.place_look(
            resolver,
            (object, template, look, aligned, creature::Dressing::AsMade),
            (position, facing),
            models,
        )
    }

    /// A creature of `appearance.2da` row `appearance` wearing `armour` (a
    /// UTI) or nothing on its body, put on or taken off as `dressing` says,
    /// and `headgear` (a UTI) or nothing on its head, with the head of
    /// `heads.2da` row `head` where one is given (else the row's own),
    /// dressed for `aligned`, as `place` places one of a template. `owners`
    /// are the archives of the modules that hold the armour and the
    /// headgear when they are a module's own (`worn_model`).
    pub fn place_appearance(
        &mut self,
        resolver: &Resolver,
        (appearance, (armour, dressing), head, headgear): Outfit<'_>,
        (armour_owner, owner): Owners<'_>,
        aligned: creature::Aligned,
        (position, facing): ([f32; 3], f32),
        models: &mut Vec<Placed>,
    ) -> Result<Option<CreatureView>, String> {
        let name = format!("appearance {appearance}");
        let source = ResolverSource(resolver);
        let dressed = OwnItems {
            scene: &source,
            owner: armour_owner.map(ResolverSource),
        };
        let mut used_base = false;
        let mut look = match creature::resolve_dressed(
            &dressed,
            appearance,
            armour.map(str::to_string),
            dressing,
            &mut self.tables,
        ) {
            Ok(mut look) => {
                self.resolve_head_fallback(resolver, &mut look);
                look
            }
            Err(refusal) if Self::should_fallback_appearance(resolver, &refusal) => {
                let base = BaseAppearanceSource(ResolverSource(resolver));
                let base_dressed = OwnItems {
                    scene: &base,
                    owner: armour_owner.map(ResolverSource),
                };
                match creature::resolve_dressed(
                    &base_dressed,
                    appearance,
                    armour.map(str::to_string),
                    dressing,
                    &mut self.base_tables,
                ) {
                    Ok(look) => {
                        self.warn_base_appearance(&refusal);
                        used_base = true;
                        look
                    }
                    Err(_) => return Err(format!("{name}: {refusal:?}")),
                }
            }
            Err(refusal) => return Err(format!("{name}: {refusal:?}")),
        };
        if let Some(head) = head {
            let heads = if used_base {
                let base = BaseAppearanceSource(ResolverSource(resolver));
                self.base_tables.get(&base, "heads")
            } else {
                self.tables.get(&source, "heads").or_else(|| {
                    resolver.has_mod_copy("heads", ResType::TWO_DA).then(|| {
                        let base = BaseAppearanceSource(ResolverSource(resolver));
                        self.base_tables.get(&base, "heads")
                    })?
                })
            };
            look.head = heads.and_then(|heads| heads.resref(usize::from(head), "head"));
            look.head_row = Some(usize::from(head));
        }
        look.headgear =
            headgear.and_then(|item| worn_model(owner, &source, &mut self.tables, item));
        self.place_look(
            resolver,
            (0, &name, look, aligned, dressing),
            (position, facing),
            models,
        )
    }

    /// A creature whose template no module of the session ships, placed as
    /// `place` places one of a template. Its look is built from what the
    /// party table keeps of it (`Kept`). `owners` are the archives of the
    /// modules that hold its armour, its headgear and its weapons when they
    /// are a module's own (`OwnItems`, `worn_model`). Its sound set is not
    /// kept, so it has none.
    pub fn place_kept(
        &mut self,
        (resolver, game): (&Resolver, Game),
        (object, template, kept): (u32, &str, &Kept),
        [armour_owner, headgear_owner, right_owner, left_owner]: KeptOwners<'_>,
        (position, facing): ([f32; 3], f32),
        models: &mut Vec<Placed>,
    ) -> Result<Option<CreatureView>, String> {
        let source = ResolverSource(resolver);
        let own = |owner: Option<_>| OwnItems {
            scene: &source,
            owner: owner.map(ResolverSource),
        };
        let dressed = own(armour_owner);
        let armour = kept
            .armour
            .as_deref()
            .map(|item| sim::inventory::resref_of(item).to_string());
        let mut look = match creature::resolve_appearance(
            &dressed,
            kept.appearance,
            armour.clone(),
            &mut self.tables,
        ) {
            Ok(mut look) => {
                self.resolve_head_fallback(resolver, &mut look);
                look
            }
            Err(refusal) if Self::should_fallback_appearance(resolver, &refusal) => {
                let base = BaseAppearanceSource(ResolverSource(resolver));
                let base_dressed = OwnItems {
                    scene: &base,
                    owner: armour_owner.map(ResolverSource),
                };
                match creature::resolve_appearance(
                    &base_dressed,
                    kept.appearance,
                    armour,
                    &mut self.base_tables,
                ) {
                    Ok(look) => {
                        self.warn_base_appearance(&refusal);
                        look
                    }
                    Err(_) => {
                        self.refusals.push(format!("{template}: {refusal:?}"));
                        return Ok(None);
                    }
                }
            }
            Err(refusal) => {
                self.refusals.push(format!("{template}: {refusal:?}"));
                return Ok(None);
            }
        };
        let tables = &mut self.tables;
        look.headgear = kept.headgear.as_deref().and_then(|item| {
            worn_model(
                headgear_owner,
                &source,
                tables,
                sim::inventory::resref_of(item),
            )
        });
        // Each hand's model and whether it is a lightsaber, a module's own
        // weapon read from that module.
        let hands = [right_owner, left_owner];
        let [(right, right_saber), (left, left_saber)] = std::array::from_fn(|nth| {
            let Some(item) = kept.weapons[nth].as_deref() else {
                return (None, None);
            };
            let (item, held) = (sim::inventory::resref_of(item), own(hands[nth]));
            let model = creature::item_model_with(&held, item, tables);
            (model, creature::lightsaber(&held, item, tables))
        });
        (look.right_weapon, look.left_weapon) = (right, left);
        look.weapon_sabers = [right_saber, left_saber];
        let aligned = aligned_of(game, kept.good_evil);
        self.place_look(
            resolver,
            (object, template, look, aligned, creature::Dressing::Changed),
            (position, facing),
            models,
        )
    }

    /// `look` (`template`'s, as the notes name it), dressed for `aligned`
    /// (`creature::align`), placed as `place` says.
    fn place_look(
        &mut self,
        resolver: &Resolver,
        (object, template, mut look, aligned, dressing): (
            u32,
            &str,
            creature::CreatureLook,
            creature::Aligned,
            creature::Dressing,
        ),
        (position, facing): ([f32; 3], f32),
        models: &mut Vec<Placed>,
    ) -> Result<Option<CreatureView>, String> {
        let source = ResolverSource(resolver);
        if self.tables.get(&source, "appearance").is_none()
            && resolver.has_mod_copy("appearance", ResType::TWO_DA)
        {
            let base = BaseAppearanceSource(ResolverSource(resolver));
            creature::align(&base, &mut look, aligned, &mut self.base_tables);
        } else {
            creature::align(&source, &mut look, aligned, &mut self.tables);
        }
        let loaded = &mut self.models;
        let mut body = match cached(loaded, resolver, &look.body)? {
            Some(body) => body,
            None => {
                // If a modded `appearance.2da` (e.g. a cross-game TSL table
                // dropped into K1's `override/`) points this row at a model
                // absent from the install, fall back to the base game's
                // `appearance.2da` so the creature still renders visibly.
                let fallback = if resolver.has_mod_copy("appearance", ResType::TWO_DA) {
                    let base = BaseAppearanceSource(ResolverSource(resolver));
                    creature::resolve_dressed(
                        &base,
                        look.appearance,
                        look.armour.clone(),
                        dressing,
                        &mut self.base_tables,
                    )
                    .ok()
                    .and_then(|mut resolved| {
                        creature::align(&base, &mut resolved, aligned, &mut self.base_tables);
                        resolved.headgear = look.headgear.clone();
                        resolved.right_weapon = look.right_weapon.clone();
                        resolved.left_weapon = look.left_weapon.clone();
                        resolved.weapon_sabers = look.weapon_sabers;
                        resolved.sound_set = look.sound_set;
                        resolved.death_sound = look.death_sound.clone();
                        resolved.good_evil = look.good_evil;
                        resolved.hologram = look.hologram;
                        cached(loaded, resolver, &resolved.body)
                            .ok()
                            .flatten()
                            .map(|ir| (resolved, ir))
                    })
                } else {
                    None
                };
                if let Some((resolved, ir)) = fallback {
                    warn!(
                        "{template}: modded appearance.2da row {} names missing model {}; falling back to base model {}",
                        look.appearance, look.body, resolved.body
                    );
                    look = resolved;
                    ir
                } else {
                    self.missing_models.push(look.body.clone());
                    return Ok(None);
                }
            }
        };
        retexture(&mut body, look.body_texture.as_deref());
        if let Some(texture) = &look.missing_body_texture
            && !self.missing_body_textures.contains(texture)
        {
            self.missing_body_textures.push(texture.clone());
        }
        let hook_node = body.node_index(hooks::HEAD_HOOK);
        let hook = hook_node.map(|node| body.nodes[node].world);
        let world_of = |name: &str| {
            body.node(name)
                .map(|node| [node.world[0][3], node.world[1][3], node.world[2][3]])
        };
        self.notes.push(format!(
            "{template} at {position:?}: body {} (super {:?}), head {:?}, headhook {:?}, head node {:?}, type {}",
            look.body,
            body.supermodel,
            look.head,
            world_of(hooks::HEAD_HOOK),
            world_of("head"),
            look.model_type
        ));
        let creature_type = creature::creature_model(&look.model_type);
        let found = &mut self.named;
        let mut named = |loaded: &mut BTreeMap<_, _>, creature: &'static str, other| {
            let key = (look.body.clone(), creature_type, creature);
            if let Some(clip) = found.get(&key) {
                return Ok(clip.clone());
            }
            let clip = creature_clip(loaded, resolver, &body, creature_type, creature, other)?;
            found.insert(key, clip.clone());
            Ok::<_, String>(clip)
        };
        let idle = named(loaded, "cpause1", "pause1")?;
        if idle.is_none() {
            // A body whose whole chain has no idle stands at rest, as in
            // the game (the turrets); only a broken chain is a fault.
            match broken_chain(loaded, resolver, &body)? {
                Some(missing) => self.missing_clips.push(format!(
                    "{}: idle (supermodel {missing} missing)",
                    look.body
                )),
                None => self
                    .notes
                    .push(format!("{}: no idle, stands at rest", look.body)),
            }
        }
        let humanoid = asset_ja::rig::is_humanoid(&body);
        // Each body's scripted clips, looked up once, a creature model
        // type's by its creature names first.
        let acted = match self.acted.get(&look.body) {
            Some(acted) => acted.clone(),
            None => {
                let acted = scripted_clips(loaded, resolver, creature_type, &body)?;
                self.acted.insert(look.body.clone(), acted.clone());
                acted
            }
        };
        let source = ResolverSource(resolver);
        let strides = creature::strides(&source, look.appearance, &mut self.tables)
            .unwrap_or(crate::play::STRIDES);
        let ground_tilt = creature::ground_tilt(&source, look.appearance, &mut self.tables);
        let head_arc_v = creature::head_arc_v(&source, look.appearance, &mut self.tables);
        let injured_anim_off =
            creature::injured_anim_off(&source, look.appearance, &mut self.tables);
        let clips = if humanoid {
            // Its own clips out of a fight (`gait`).
            CreatureClips {
                pause: idle.clone(),
                walk: named(loaded, "cwalk", "walk")?,
                run: named(loaded, "crun", "run")?,
                acted,
                strides,
                creature: creature_type,
                loose: crate::loose_parts::worn(
                    (loaded, &mut self.loose),
                    resolver,
                    (&body, look.head.as_deref()),
                )?,
                ..CreatureClips::default()
            }
        } else {
            CreatureClips {
                pause: idle.clone(),
                walk: named(loaded, "cwalk", "walk")?,
                run: named(loaded, "crun", "run")?,
                die: named(loaded, "cdie", "die")?,
                dead: named(loaded, "cdead", "dead")?,
                getup: named(loaded, "cgetupdead", "getupdead")?,
                acted,
                strides,
                creature: creature_type,
                loose: None,
            }
        };
        let body_index = models.len();
        // Weapons at their hand nodes (as reone hangs them: right weapon on
        // `rhand`, left on `lhand`), static in the hand.
        let weapons: Vec<(usize, String, usize, Matrix)> = [
            (look.right_weapon.as_ref(), hooks::RIGHT_HAND),
            (look.left_weapon.as_ref(), hooks::LEFT_HAND),
        ]
        .into_iter()
        .enumerate()
        .filter_map(|(slot, (model, hand))| {
            let node = body.node_index(hand)?;
            Some((slot, model?.clone(), node, body.nodes[node].world))
        })
        .collect();
        // Models face +Y; a creature's GIT direction turns it by
        // `-atan2(x, y)` (as xoreos and reone read it): its angle minus 90°.
        let turn = facing - std::f32::consts::FRAC_PI_2;
        // The body, and what hangs from its nodes, at the creature's place.
        let at = |ir: ModelIr| Placed {
            facing: turn,
            ..Placed::at(ir, position)
        };
        // Its body and head take its env map, its weapons do not.
        let envmap = Some(WornEnvMap(
            look.envmap.resolve(self.default_envmap.as_deref()),
        ));
        models.push(Placed {
            clip: idle.clone(),
            envmap: envmap.clone(),
            ..at(body)
        });
        self.placed += 1;
        let mut head_rigid = HeadRigid::default();
        if let (Some(head), Some(hook), Some(hook_node)) = (&look.head, hook, hook_node) {
            match cached(loaded, resolver, head)? {
                Some(mut ir) => {
                    retexture_head(&mut ir, look.head_texture.as_deref());
                    head_rigid =
                        head_rigid_in_chain(loaded, resolver, &models[body_index].ir, &ir)?;
                    models.push(Placed {
                        attach: Some(hook),
                        hook: Some((body_index, hook_node)),
                        clip: (idle.as_ref()).map(|clip| {
                            crate::model_file::lids(
                                &held_at_rest(clip, head_rigid.rest_turns.as_deref()),
                                &ir,
                                head_rigid.lids,
                            )
                        }),
                        envmap,
                        ..at(ir)
                    });
                    let head = models.len() - 1;
                    if let Some(missing) =
                        hang_headgear(loaded, resolver, models, head, look.headgear.as_deref())?
                    {
                        self.missing_models.push(missing);
                    }
                }
                None => self.missing_models.push(head.clone()),
            }
        }
        let mut held = [None; 2];
        for (slot, weapon, node, world) in weapons {
            match load_weapon_model(loaded, resolver, &weapon)? {
                Some(ir) => {
                    held[slot] = Some(models.len());
                    models.push(Placed {
                        attach: Some(world),
                        hook: Some((body_index, node)),
                        ..at(ir)
                    });
                    self.weapons += 1;
                }
                None => self.missing_models.push(weapon),
            }
        }
        let cry = look.death_sound.as_ref().and_then(|name| {
            let clip = self
                .cries
                .entry(name.clone())
                .or_insert_with(|| cry_clip(resolver, name))
                .clone()?;
            Some((name.clone(), clip))
        });
        let body_ir = &models[body_index].ir;
        let fx = (self.body_fx(resolver, &look.body, body_ir)).map(|fx| OwnFx {
            model: body_index,
            ..fx
        });
        Ok(Some(CreatureView {
            object,
            body: body_index,
            humanoid,
            clips,
            weapons: held,
            weapon_sabers: look.weapon_sabers,
            cry,
            sound_set: look.sound_set,
            fx,
            ground_tilt,
            head_arc_v,
            injured_anim_off,
            aligned: look.head_row.map(|_| aligned),
            hologram: look.hologram,
            head_rigid,
        }))
    }

    /// Body `name`'s emitters, lights and keyed glow (`Plays::Body`; `ir` its
    /// model), read the first time; `None` for a body with none of them, or
    /// whose model does not read.
    fn body_fx(&mut self, resolver: &Resolver, name: &str, ir: &ModelIr) -> Option<OwnFx> {
        if let Some(fx) = self.emitters.get(name) {
            return fx.clone();
        }
        let fx = match parsed_arc(resolver, name) {
            Ok(parsed) => parsed.map(|parsed| fx_through_chain_cached(resolver, name, &parsed)),
            Err(why) => {
                warn!("{name}: its emitters are not read: {why}");
                None
            }
        };
        let fx = fx.filter(|fx| body_has_fx(fx, ir)).map(|fx| OwnFx {
            model: 0,
            plays: Plays::Body,
            chunks: Arc::new(fx.chunks(resolver)),
            fx,
        });
        self.emitters.insert(name.to_string(), fx.clone());
        fx
    }
}

/// Whether a creature's body (`ir`, its effects `fx`) has lights or
/// emitters, or a mesh whose glow its clips change.
fn body_has_fx(fx: &ModelFx, ir: &ModelIr) -> bool {
    !ir.lights.is_empty() || !fx.emitters.is_empty() || fx.animates_glow(ir)
}

/// A death line's clip: a streamed sound, or a WAV in the archives.
fn cry_clip(resolver: &Resolver, name: &str) -> Option<audio::Clip> {
    let bytes = match resolver.voice(name) {
        Some(location) => location.read().ok()?,
        None => resolver.find(name, ResType::WAV)?.location.read().ok()?,
    };
    audio::Clip::kotor(&bytes).ok()
}

/// An ARE colour, packed with red in the low byte (as reone
/// reads it).
fn unpack_colour(packed: u32) -> [f32; 3] {
    [0, 8, 16].map(|shift| ((packed >> shift) & 0xff) as f32 / 255.0)
}

/// The viewers' field of view (degrees): `camerastyle.2da`'s first row's
/// view angle.
pub const DEFAULT_VIEW_ANGLE: f32 = 55.0;

/// `dialoganimations.2da`'s `CU_PB_Range`, row by row (0 where blank).
pub fn pull_backs(resolver: &Resolver) -> Vec<f32> {
    resolver
        .two_da("dialoganimations")
        .map_or_else(Vec::new, |table| {
            (0..table.cells.len())
                .map(|row| table.float(row, "CU_PB_Range").unwrap_or(0.0))
                .collect()
        })
}

/// Model + walkable world-space triangles exported for a single room.
pub type RoomExport = (Option<ModelIr>, Vec<[[f32; 3]; 3]>);

/// A room as `module_scene` builds it (same mesh order), with its walkable
/// walkmesh faces in world space: what `kjk export-room` writes.
pub fn room_for_export(resolver: &Resolver, room: &str) -> Result<RoomExport, String> {
    let ir = parsed_or_left_out_arc(resolver, room).map(|parsed| ModelIr::from_model(&parsed));
    let walkable = walkable_surfaces(resolver);
    Ok((ir, floor(resolver, room, &walkable)?))
}

/// Any standalone placeable or door model as `kjk` builds it (same mesh
/// order and node hierarchy): what `kjk export-model` writes.
pub fn model_for_export(resolver: &Resolver, model: &str) -> Option<ModelIr> {
    parsed_or_left_out_arc(resolver, model).map(|parsed| ModelIr::from_model(&parsed))
}

/// Rows of `surfacemat.2da` whose `Walk` is set (`collision_odyssey::Surfaces`).
fn walkable_surfaces(resolver: &Resolver) -> Vec<bool> {
    resolver
        .two_da("surfacemat")
        .map_or_else(Vec::new, |table| {
            collision_odyssey::Surfaces::from_2da(&table)
                .rows
                .iter()
                .map(|row| row.walk)
                .collect()
        })
}

/// The walkable faces of a room's walkmesh. Room walkmeshes are stored in
/// world space (reone adds them to the scene untransformed).
fn floor(resolver: &Resolver, room: &str, walkable: &[bool]) -> Result<Vec<[[f32; 3]; 3]>, String> {
    let Some(found) = resolver.find(room, ResType::WOK) else {
        return Ok(Vec::new());
    };
    let walkmesh = found
        .location
        .read()
        .map_err(|error| error.to_string())
        .and_then(|bytes| Walkmesh::parse(&bytes).map_err(|error| error.to_string()))
        .map_err(|why| format!("{room}.wok: {why}"))?;
    if walkable.is_empty() && !walkmesh.faces.is_empty() {
        return Err(format!(
            "{room}.wok: no walkable materials (surfacemat.2da)"
        ));
    }
    Ok(walkmesh
        .faces
        .iter()
        .filter(|face| {
            walkable
                .get(face.material as usize)
                .copied()
                .unwrap_or(false)
        })
        .filter_map(|face| {
            let corner = |i: usize| walkmesh.vertices.get(face.vertices[i] as usize).copied();
            Some([corner(0)?, corner(1)?, corner(2)?])
        })
        .collect())
}

/// The model `item` (an item template) is drawn with: read from `source`,
/// else, for a module's own template (`sim::inventory::own_template`), from
/// `owner`, the archives of the module that holds it. A party member may
/// wear such an item far from that module (Davik's Visor, from his estate
/// on Taris), where `source` lacks its template.
pub fn worn_model(
    owner: Option<&Resolver>,
    source: &ResolverSource,
    tables: &mut asset_odyssey::tables::Tables,
    item: &str,
) -> Option<String> {
    creature::item_model_with(source, item, tables)
        .or_else(|| creature::item_model(&ResolverSource(owner?), item))
}

/// A model through a per-load cache.
/// `headgear` (a model) hung on the head `models[head]` at its
/// `gogglehook`, as reone hangs a mask: it follows that node, as a weapon
/// follows its hand. Nothing for a head without the hook; the model's
/// name when the install lacks it.
pub fn hang_headgear(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    models: &mut Vec<Placed>,
    head: usize,
    headgear: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(name) = headgear else {
        return Ok(None);
    };
    let Some(node) = models[head].ir.node_index(hooks::HEADGEAR_HOOK) else {
        return Ok(None);
    };
    let Some(ir) = cached(cache, resolver, name)? else {
        return Ok(Some(name.to_string()));
    };
    let on = &models[head];
    let placed = Placed {
        hook: Some((head, node)),
        facing: on.facing,
        ..Placed::at(ir, on.offset)
    };
    models.push(placed);
    Ok(None)
}

/// Derives the default variation-1 model name (e.g. `w_hvyblstr_006` ->
/// `w_hvyblstr_001`) when an equipped weapon model is missing or has no meshes.
pub fn weapon_fallback_name(name: &str) -> Option<String> {
    if name.len() <= 4 || name.to_ascii_lowercase().starts_with("g_w_null") {
        return None;
    }
    let split = name.len() - 4;
    let (prefix, suffix) = name.split_at(split);
    if !suffix.starts_with('_') || !suffix[1..].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if &suffix[1..] == "001" {
        return None;
    }
    Some(format!("{prefix}_001"))
}

/// Loads a creature's equipped weapon model (`name`), falling back to variation
/// `_001` when a variation model is missing or has zero meshes (such as K1's
/// `w_hvyblstr_006` used by heavy blaster pistols).
pub fn load_weapon_model(
    loaded: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    name: &str,
) -> Result<Option<ModelIr>, String> {
    let explicit_null = name.to_ascii_lowercase().starts_with("g_w_null");
    if let Some(ir) = cached(loaded, resolver, name)?
        && (!ir.meshes.is_empty() || explicit_null)
    {
        return Ok(Some(ir));
    }
    let Some(fallback) = weapon_fallback_name(name) else {
        return Ok(None);
    };
    warn!(
        target: "viewer",
        model = %name,
        fallback = %fallback,
        "equipped weapon model missing or has no meshes; falling back to default variation"
    );
    Ok(cached(loaded, resolver, &fallback)?.filter(|ir| !ir.meshes.is_empty()))
}

pub fn cached(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    name: &str,
) -> Result<Option<ModelIr>, String> {
    Ok(read_into(cache, resolver, name)?.cloned())
}

/// A model in the per-load cache, read the first time, borrowed (a clip's
/// lookup through a supermodel chain copies no model).
fn read_into<'c>(
    cache: &'c mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    name: &str,
) -> Result<Option<&'c ModelIr>, String> {
    if !cache.contains_key(name) {
        cache.insert(name.to_string(), model(resolver, name)?);
    }
    Ok(cache[name].as_ref())
}

pub(crate) enum ModelCache<'a, 'b> {
    Owned(&'a mut BTreeMap<String, Option<ModelIr>>),
    Shared {
        base: &'a BTreeMap<String, Option<ModelIr>>,
        extra: &'b mut BTreeMap<String, Option<ModelIr>>,
    },
}

impl ModelCache<'_, '_> {
    fn get_or_load<'s>(
        &'s mut self,
        resolver: &Resolver,
        name: &str,
    ) -> Result<Option<&'s ModelIr>, String> {
        match self {
            ModelCache::Owned(cache) => read_into(cache, resolver, name),
            ModelCache::Shared { base, extra } => {
                if let Some(found) = base.get(name) {
                    return Ok(found.as_ref());
                }
                read_into(extra, resolver, name)
            }
        }
    }
}

/// The clip `name` that the function `clip` finds in the chain of
/// `models[at]`, as that model plays it. A model hung on another model, such
/// as a head on its body, holds its rigid nodes at its own rest where the
/// clip keys them only at the rest of the model it hangs on or of one of
/// that model's supermodels (`head_rest_turns_in_chain`).
pub fn placed_clip(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    (models, at): (&[Placed], usize),
    name: &str,
) -> Result<Option<Arc<AnimationIr>>, String> {
    let model = &models[at];
    let Some(found) = clip(cache, resolver, &model.ir, name)? else {
        return Ok(None);
    };
    let Some(body) = model.hook.and_then(|(body, _)| models.get(body)) else {
        return Ok(Some(found));
    };
    let turns = head_rest_turns_in_chain(cache, resolver, &body.ir, &model.ir)?;
    let gain = crate::model_file::load(resolver, &model.ir.name).and_then(|s| s.eyelids);
    Ok(Some(crate::model_file::lids(
        &held_at_rest(&found, turns.as_deref()),
        &model.ir,
        gain,
    )))
}

/// A clip by name from a model or its supermodel chain (as reone
/// finds it: the model's own first, then its supermodel's).
/// Lists every distinct animation clip name available on `model` or any
/// ancestor in its supermodel chain, sorted alphabetically, along with its
/// duration in seconds.
pub fn list_clips_in_chain(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    model: &ModelIr,
) -> Vec<(String, f32)> {
    let mut clips: BTreeMap<String, f32> = BTreeMap::new();
    for anim in &model.animations {
        clips.entry(anim.name.clone()).or_insert(anim.length);
    }
    let mut seen = vec![model.name.to_ascii_lowercase()];
    let mut next = next_supermodel(model, &mut seen);
    while let Some(super_name) = next {
        let Ok(Some(parent)) = cached(cache, resolver, &super_name) else {
            break;
        };
        for anim in &parent.animations {
            clips.entry(anim.name.clone()).or_insert(anim.length);
        }
        next = next_supermodel(&parent, &mut seen);
    }
    clips.into_iter().collect()
}

/// The chain stops at `null`, an empty name, a missing model, or a model
/// already seen.
pub fn clip(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    model: &ModelIr,
    name: &str,
) -> Result<Option<Arc<AnimationIr>>, String> {
    let mut lookup = ModelCache::Owned(cache);
    clip_in(&mut lookup, resolver, model, name)
}

pub(crate) fn clips_for(model: &ModelIr) -> Arc<HashMap<String, Arc<AnimationIr>>> {
    if model.id != 0 {
        let mut cache = MODEL_CLIPS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = cache
            .get_or_insert_with(|| LruCache::new(MODEL_CLIPS_CAP, usize::MAX))
            .get(&model.id)
        {
            return found.clone();
        }
    }
    let mut map = HashMap::with_capacity(model.animations.len());
    for anim in &model.animations {
        map.entry(anim.name.clone())
            .or_insert_with(|| Arc::new(anim.clone()));
    }
    let arc = Arc::new(map);
    if model.id != 0 {
        let mut cache = MODEL_CLIPS.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .get_or_insert_with(|| LruCache::new(MODEL_CLIPS_CAP, usize::MAX))
            .insert(model.id, arc.clone(), 0);
    }
    arc
}

pub(crate) fn clip_in(
    cache: &mut ModelCache<'_, '_>,
    resolver: &Resolver,
    model: &ModelIr,
    name: &str,
) -> Result<Option<Arc<AnimationIr>>, String> {
    let find = |model: &ModelIr| clips_for(model).get(name).cloned();
    if let Some(found) = find(model) {
        return Ok(Some(found));
    }
    let talking = name.starts_with("tlk");
    let mut seen = vec![model.name.to_ascii_lowercase()];
    let mut next = next_supermodel(model, &mut seen);
    while let Some(super_name) = next {
        let Some(parent) = cache.get_or_load(resolver, &super_name)? else {
            break;
        };
        if let Some(adapted) =
            find(parent).and_then(|found| adapt_borrowed_clip(model, parent, found, talking))
        {
            return Ok(Some(adapted));
        }
        next = next_supermodel(parent, &mut seen);
    }
    Ok(None)
}

/// How many `(target, parent)` model pairs each of `pair_cached`'s caches keeps.
const PAIR_CACHE_CAP: usize = 512;

/// A cache of what is worked out for a `(target, parent)` pair of parsed
/// models, keyed by their `ModelIr::id` values so models from different
/// campaigns, profiles, or module overrides never collide. `None` stands for
/// an empty result, so a pair with nothing to adapt allocates nothing.
type PairCache<T> = Mutex<Option<LruCache<(u64, u64), Option<Arc<T>>>>>;

/// `compute` for the pair `target` and `parent`, kept in `cache` and worked
/// out only the first time when both models carry a non-zero `ModelIr::id`.
/// `compute` returns `None` for an empty result.
fn pair_cached<T>(
    cache: &PairCache<T>,
    (target, parent): (&ModelIr, &ModelIr),
    compute: impl FnOnce() -> Option<T>,
) -> Option<Arc<T>> {
    let cacheable = target.id != 0 && parent.id != 0;
    let key = (target.id, parent.id);
    if cacheable {
        let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = cache
            .get_or_insert_with(|| LruCache::new(PAIR_CACHE_CAP, usize::MAX))
            .get(&key)
        {
            return found.clone();
        }
    }
    let entry = compute().map(Arc::new);
    if cacheable {
        let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .get_or_insert_with(|| LruCache::new(PAIR_CACHE_CAP, usize::MAX))
            .insert(key, entry.clone(), 0);
    }
    entry
}

/// `asset_odyssey::anim::unsafe_rigid_nodes` by pair, so safe pairs check in
/// O(1).
static UNSAFE_RIGID_CACHE: PairCache<std::collections::HashSet<String>> = Mutex::new(None);

fn unsafe_rigid_nodes_cached(
    target: &ModelIr,
    parent: &ModelIr,
) -> Option<Arc<std::collections::HashSet<String>>> {
    pair_cached(&UNSAFE_RIGID_CACHE, (target, parent), || {
        let nodes = asset_odyssey::anim::unsafe_rigid_nodes(target, parent);
        (!nodes.is_empty()).then_some(nodes)
    })
}

/// Adapts a clip borrowed from `parent` for `target`:
/// - First, rigid nodes of `target` that the clip keys only at `parent`'s
///   rest are held at `target`'s own rest (`held_at_rest`).
/// - When `target` has no unsafe rigid-mesh nodes relative to `parent` (or the
///   clip no longer turns any of them), returns that clip. It is the shared
///   `Arc<AnimationIr>`, untouched, when no node was held.
/// - For talking clips (`tlk*`), vetoes the borrowed clip so models like
///   `n_rakata` keep their upright speaking pose (#682).
/// - For non-talking borrowed clips (`die`, `listen`, `hturnl`, `meditate`,
///   etc.), clears orientation keys only on the unsafe rigid-mesh tracks so
///   the body keeps its animation while rigid eye meshes stay at rest.
fn adapt_borrowed_clip(
    target: &ModelIr,
    parent: &ModelIr,
    clip: Arc<AnimationIr>,
    talking: bool,
) -> Option<Arc<AnimationIr>> {
    let clip = held_at_rest(&clip, rigid_rest_turns_cached(target, parent).as_deref());
    match unsafe_rigid_nodes_cached(target, parent) {
        Some(unsafe_nodes) if !asset_odyssey::anim::clip_avoids_nodes(&clip, &unsafe_nodes) => {
            (!talking).then(|| {
                Arc::new(asset_odyssey::anim::clip_without_node_orientations(
                    &clip,
                    &unsafe_nodes,
                ))
            })
        }
        _ => Some(clip),
    }
}

/// `clip` as a model plays it when the rigid nodes in `turns` hold the
/// model's own rest (`asset_odyssey::anim::clip_holding_rigid_rest`). It is
/// `clip` itself when no node is held or there are no `turns`.
pub fn held_at_rest(clip: &Arc<AnimationIr>, turns: Option<&RestTurns>) -> Arc<AnimationIr> {
    turns
        .and_then(|turns| asset_odyssey::anim::clip_holding_rigid_rest(clip, turns))
        .map_or_else(|| Arc::clone(clip), Arc::new)
}

/// `asset_odyssey::anim::rigid_rest_turns` by pair.
static RIGID_REST_TURNS_CACHE: PairCache<RestTurns> = Mutex::new(None);

fn rigid_rest_turns_cached(target: &ModelIr, parent: &ModelIr) -> Option<Arc<RestTurns>> {
    pair_cached(&RIGID_REST_TURNS_CACHE, (target, parent), || {
        let turns = asset_odyssey::anim::rigid_rest_turns(target, parent);
        (!turns.is_empty()).then_some(turns)
    })
}

/// `rigid_rest_turns_cached` for `head`, against `body` and against each
/// supermodel down `body`'s chain. A node gets the rest of every one of
/// these models whose rest differs from the head's, because the head plays
/// clips from all of them (`clip_in`). Unlike `head_unsafe_nodes_in_chain`,
/// the body itself is checked too, because the body's own clips also play
/// on the head. Returns `None` when no model gives any node.
fn head_rest_turns_in_chain(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    body: &ModelIr,
    head: &ModelIr,
) -> Result<Option<Arc<RestTurns>>, String> {
    let mut combined: Option<RestTurns> = None;
    let mut add = |parent: &ModelIr| {
        let turns = rigid_rest_turns_cached(head, parent);
        for (node, rests) in turns.iter().flat_map(|turns| turns.iter()) {
            (combined.get_or_insert_with(HashMap::new))
                .entry(node.clone())
                .or_default()
                .extend(rests);
        }
    };
    add(body);
    for_each_supermodel(cache, resolver, body, add)?;
    Ok(combined.map(Arc::new))
}

/// Calls `visit` on each supermodel down `body`'s chain, nearest first,
/// stopping at the first one that is missing or already seen.
fn for_each_supermodel(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    body: &ModelIr,
    mut visit: impl FnMut(&ModelIr),
) -> Result<(), String> {
    let mut seen = vec![body.name.to_ascii_lowercase()];
    let mut next = next_supermodel(body, &mut seen);
    while let Some(super_name) = next {
        let Some(parent) = read_into(cache, resolver, &super_name)? else {
            break;
        };
        visit(parent);
        next = next_supermodel(parent, &mut seen);
    }
    Ok(())
}

/// Both rules for `head`'s rigid nodes under the clips of `body`'s chain
/// (`head_unsafe_nodes_in_chain` and `head_rest_turns_in_chain`).
pub fn head_rigid_in_chain(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    body: &ModelIr,
    head: &ModelIr,
) -> Result<HeadRigid, String> {
    Ok(HeadRigid {
        lids: crate::model_file::load(resolver, &head.name).and_then(|s| s.eyelids),
        unsafe_nodes: head_unsafe_nodes_in_chain(cache, resolver, body, head)?,
        rest_turns: head_rest_turns_in_chain(cache, resolver, body, head)?,
    })
}

/// Union of `unsafe_rigid_nodes_cached` for `head` against every supermodel in
/// `body`'s supermodel chain (`None` when every supermodel in the chain is safe
/// for `head`, the common case).
fn head_unsafe_nodes_in_chain(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    body: &ModelIr,
    head: &ModelIr,
) -> Result<Option<Arc<std::collections::HashSet<String>>>, String> {
    let mut combined: Option<std::collections::HashSet<String>> = None;
    for_each_supermodel(cache, resolver, body, |parent| {
        if let Some(nodes) = unsafe_rigid_nodes_cached(head, parent) {
            combined
                .get_or_insert_with(std::collections::HashSet::new)
                .extend(nodes.iter().cloned());
        }
    })?;
    Ok(combined.map(Arc::new))
}

const MODEL_CLIPS_CAP: usize = 128;

type ModelClipsCache = LruCache<u64, Arc<HashMap<String, Arc<AnimationIr>>>>;

/// Per-model animation index shared across every body in a chain for O(1)
/// lookups, keyed by `ModelIr::id` so models from different campaigns,
/// profiles, or module overrides never share entries.
static MODEL_CLIPS: Mutex<Option<ModelClipsCache>> = Mutex::new(None);

/// A body's clips for what scripts and the engine play on it:
/// `acting::clips` (with `creature`, a creature model's own `c…` name
/// first, `creature_clip`), `animations.2da`'s rows by number
/// (`creature::row_clips`: a round's swings and answers among them,
/// `acting::stance_of`), the first of each constant's names the body's
/// chain has. The animations of mods come last (`mod_anims`).
pub fn scripted_clips(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    creature: bool,
    body: &ModelIr,
) -> Result<Vec<(u16, Arc<AnimationIr>)>, String> {
    let rows = creature::animation_rows(&ResolverSource(resolver));
    let mut lookup = ModelCache::Owned(cache);
    scripted_clips_in(&mut lookup, resolver, creature, body, &rows)
}

fn scripted_clips_in(
    cache: &mut ModelCache<'_, '_>,
    resolver: &Resolver,
    creature: bool,
    body: &ModelIr,
    rows: &[(String, bool)],
) -> Result<Vec<(u16, Arc<AnimationIr>)>, String> {
    let mut acted = Vec::new();
    for (animation, name) in crate::acting::clips() {
        let own = format!("c{name}");
        if let Some(found) = creature_clip_in(cache, resolver, body, creature, &own, name)? {
            acted.push((animation, found));
        }
    }
    // Attacks for a body on its own clips (a retargeted one swings and aims
    // JA's way), and for a creature model on JA's skeleton. A body on its
    // own clips that is not a creature model walks and runs with a rifle
    // held up (HK-47).
    let own = !asset_ja::rig::is_humanoid(body);
    let attacks = creature || own;
    let engine = crate::acting::ready_names(creature)
        .chain(crate::acting::draw_names())
        .chain(crate::acting::flinch_names(creature))
        .chain(
            attacks
                .then(|| crate::acting::attack_names(creature))
                .into_iter()
                .flatten(),
        )
        .chain(
            (own && !creature)
                .then(crate::acting::rifle_gait_names)
                .into_iter()
                .flatten(),
        )
        // A body on its own clips that is not a creature model crouches
        // with its own kneel and stealth walk (`acting::CROUCH`).
        .chain(
            (own && !creature)
                .then(crate::acting::crouch_names)
                .into_iter()
                .flatten(),
        )
        // A retargeted body swings a stun baton and bare hands with KOTOR's own clips.
        .chain(
            (!attacks)
                .then(crate::acting::baton_names)
                .into_iter()
                .flatten(),
        )
        .chain(
            (!attacks)
                .then(crate::acting::unarmed_names)
                .into_iter()
                .flatten(),
        );
    for (animation, name) in engine {
        if let Some(found) = clip_in(cache, resolver, body, &name)? {
            acted.push((animation, found));
        }
    }
    // `animations.2da`'s rows by number (TSL's scripts play them so), the
    // ones above first.
    for (animation, name) in creature::row_clips(rows) {
        if acted.iter().any(|(known, _)| *known == animation) {
            continue;
        }
        let own = format!("c{name}");
        if let Some(found) = creature_clip_in(cache, resolver, body, creature, &own, name)? {
            acted.push((animation, found));
        }
    }
    let animations = &resolver.mod_names.animations;
    acted.extend(crate::mod_anims::clips(animations, body, |model, name| {
        let Some(from) = cache.get_or_load(resolver, model)?.cloned() else {
            return Ok(None);
        };
        let found = clip_in(cache, resolver, &from, name)?;
        Ok(found.and_then(|found| adapt_borrowed_clip(body, &from, found, false)))
    })?);
    Ok(acted)
}

/// A creature's clip: a creature model (types S and L) plays its `c…` name
/// (`cpause1`) when its chain has it; otherwise the shared name (`pause1`)
/// is played. reone and xoreos ask a creature model only for the `c…`
/// name; TSL's tank, mine and construction droids ship their idle only as
/// `pause1` (QUIRKS Q-0136).
pub fn creature_clip(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    model: &ModelIr,
    creature_type: bool,
    creature: &str,
    shared: &str,
) -> Result<Option<Arc<AnimationIr>>, String> {
    let mut lookup = ModelCache::Owned(cache);
    creature_clip_in(
        &mut lookup,
        resolver,
        model,
        creature_type,
        creature,
        shared,
    )
}

fn creature_clip_in(
    cache: &mut ModelCache<'_, '_>,
    resolver: &Resolver,
    model: &ModelIr,
    creature_type: bool,
    creature: &str,
    shared: &str,
) -> Result<Option<Arc<AnimationIr>>, String> {
    if creature_type && let Some(found) = clip_in(cache, resolver, model, creature)? {
        return Ok(Some(found));
    }
    clip_in(cache, resolver, model, shared)
}

/// Every clip of `model`'s supermodel chain, its own first. A supermodel
/// that does not load ends the chain.
pub(crate) fn chain_clips(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    model: &ModelIr,
) -> Result<Vec<AnimationIr>, String> {
    let mut clips = model.animations.clone();
    let mut seen = vec![model.name.to_ascii_lowercase()];
    let mut next = next_supermodel(model, &mut seen);
    while let Some(super_name) = next {
        let Some(parent) = read_into(cache, resolver, &super_name)? else {
            break;
        };
        clips.extend(parent.animations.iter().cloned());
        next = next_supermodel(parent, &mut seen);
    }
    Ok(clips)
}

/// The first supermodel in a model's chain that does not load, if any.
pub(crate) fn broken_chain(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    model: &ModelIr,
) -> Result<Option<String>, String> {
    let mut seen = vec![model.name.to_ascii_lowercase()];
    let mut next = next_supermodel(model, &mut seen);
    while let Some(super_name) = next {
        let Some(parent) = read_into(cache, resolver, &super_name)? else {
            return Ok(Some(super_name));
        };
        next = next_supermodel(parent, &mut seen);
    }
    Ok(None)
}

/// The supermodel a chain steps to next: none at `null`, an empty name, or
/// a model already seen.
fn next_supermodel(model: &ModelIr, seen: &mut Vec<String>) -> Option<String> {
    let name = model.supermodel.as_deref()?.trim().to_ascii_lowercase();
    if name.is_empty() || name == "null" || seen.contains(&name) {
        return None;
    }
    seen.push(name.clone());
    Some(name)
}

/// Directory paths of candidate bake sources in priority order (lowest to
/// highest), exposed for `approved_tests`.
pub fn candidate_bake_paths_for(
    module: &str,
    area: &str,
    level_data: &crate::level_data::LevelData,
    bake_override: Option<&std::path::Path>,
    lightmaps: bool,
    classic: bool,
) -> Vec<Option<std::path::PathBuf>> {
    candidate_bakes_for(module, area, level_data, bake_override, lightmaps, classic)
        .into_iter()
        .map(|folder| folder.source.dir_path().map(std::path::Path::to_path_buf))
        .collect()
}
