//! `kjk play`: a KOTOR character on a stage, moved by JA's movement in the
//! sim and drawn from its snapshots (`play_view`). In a window the mouse
//! and keyboard drive it; headless, a `--moves` script does, and `--cmds`
//! takes the shots (`anim <seconds>` holds the moment, so shots repeat).
//! Each seat has a body of its own (`ROSTER` in turn, or `--body`), until
//! the party table (I19) picks them; `--body ja` draws JA's own player model
//! instead, playing the same pose unretargeted, to compare with. On a module stage, walking into a door
//! or trigger that leads out installs the next module (`sim_host`); its
//! scene is drawn with the same body (`compose`). The module's creatures
//! move and fight as the sim has them (`cast`, `combat_fx`); `--hostile`
//! and `--ally` turn some before the first install, to start a fight.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::hooks;
use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::Glm;
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::cast::{BodyRig, Rig, finger_hold};
use crate::lifecycle::ModuleResolver;
use crate::play_view::{CameraMode, PlayViewSetup};
use crate::sim_host::{Driver, Lifecycle, SimSetup};
use crate::stage::{self, Stage};
use crate::viewer::{self, LoadedScene, Placed};
use crate::viewer_ja::{self, Files};
use crate::weapons::{self, Owner};
use sim::moves::Script;

/// The keyframed sounds of the humanoid animations.
const ANIM_EVENTS: &str = "models/players/_humanoid/animevents.cfg";

pub struct Options<'a> {
    pub stage: &'a str,
    /// On a module stage: the door or waypoint to arrive at (its entry
    /// without).
    pub arrive: Option<&'a str>,
    /// Each seat's KOTOR body and head models (the seats take them in
    /// turn), or `ja` for JA's own player model.
    pub bodies: Vec<(String, String)>,
    /// Scripted input; with none, the keyboard and mouse (in a window).
    pub moves: Option<&'a str>,
    /// The camera asked for; none for the player's own choice (`camera.view`).
    pub camera: Option<CameraMode>,
    pub quirks: bool,
    /// Where to write each frame's node places (CSV).
    pub trace: Option<&'a std::path::Path>,
    /// Tags of the first module's creatures turned hostile, and allied,
    /// before it is installed (`stage::with_factions`).
    pub hostile: &'a [String],
    pub allies: &'a [String],
    /// The players the world has (1 in `kjk play`; `kjk host` makes room
    /// for more).
    pub seats: u8,
    /// Every player's sheet (`--class`), until the party table (I19).
    pub sheet: sim::combat::Sheet,
    /// What the seats past the first play: a player each (`kjk play`, a
    /// joined player's own copy of the stage), or the party's companions
    /// (a hosted module).
    pub guests: sim::Guests,
    /// Draw the sim's blades beside the drawn ones (`sim_blades`).
    pub sim_blades: bool,
    /// A recording to play back on its own stage and seats instead (a
    /// probe's bout, a session's `inputs.kjkr`): its stage, players and
    /// input replace the options'.
    pub replay: Option<sim::Recording>,
    /// The seat the camera follows in `replay` (`--seat`), else seat 0.
    pub seat: u8,
    /// Seat 0's script looks at the nearest creature with this tag, the
    /// living first (`--aim`).
    pub aim: Option<&'a str>,
    /// Script globals set before the first step (`--global`): a story's
    /// state by hand until saves carry it (I19).
    pub globals: &'a [(String, i32)],
    /// The journal entries that quests have reached before the first step, by
    /// the quests' tags (`--quest`).
    pub quests: &'a [(String, i32)],
    /// The module's scripts run for the player at the end of the first
    /// step (`--run`), and the tags of its creatures that follow the player
    /// from the start (`--follow`): a story's moment and party by hand.
    pub scripts: &'a [String],
    pub followers: &'a [String],
    /// The party's gold at the start (`--gold`): credits by hand.
    pub gold: Option<i32>,
    /// The party's XP at the start (by hand, until saves load).
    pub xp: Option<i32>,
    /// Items the party carries from the start (`--item`).
    pub items: &'a [(String, u16)],
    /// Items the player wears from the start, by template (`--equip`).
    pub equip: &'a [String],
    /// The object the player talks to at the start (`--talk`, `--dialog`).
    pub talk: Option<crate::by_hand::Talk>,
    /// Where the player stands at the start (`--at`).
    pub at: Option<crate::by_hand::Spot>,
    /// Companions' templates joined to the party at the start (`--party`).
    pub party: &'a [String],
    /// A saved game to go on from instead: its module and world replace the
    /// options' stage and arrival (the seats stay the options').
    pub save: Option<&'a sim::Save>,
    /// Told why when `save` cannot be made into a world exactly
    /// (`sim::Save::world` refused it), before the load fails with it: the
    /// menu offers the save's story then (`session_flow`).
    pub inexact: Option<&'a (dyn Fn(&str) + Sync)>,
    /// A save's story to restore instead (`saves::Story::restore`): its
    /// module the stage, the module installed fresh and the story laid over
    /// it; the save it is of is not touched.
    pub story: Option<&'a saves::Story>,
    /// The character the first seat plays as, when one was made (a new
    /// world's only: a save's players are its own).
    pub made: Option<crate::persona::Made<'a>>,
    /// Optional validated mod staging profile and runtime rulebook overlay.
    pub profile: Option<Arc<crate::profile::LoadedProfile>>,
    /// Optional `--bake <folder>` override for baked lightmaps.
    pub bake: Option<std::path::PathBuf>,
    /// Built-in native combat modes compiled into this build.
    pub combat_modes: sim::CombatModeRegistry,
    /// Force this session onto stand-in JA assets and locked Classic KOTOR
    /// even when Jedi Academy is installed (e.g. a Classic-only co-op session
    /// or a JA-free replay).
    pub force_stand_in: bool,
}

/// Everything a play run needs: the scene to draw, the sim to host, the
/// view's rig, and the fight's and the powers' effects.
pub struct Loaded {
    pub scene: LoadedScene,
    pub sim: SimSetup,
    pub view: PlayViewSetup,
    pub effects: crate::fight_effects::Setup,
    pub sounds: crate::sound::Bank,
    pub blades: crate::blade_fx::Setup,
    pub weapons: crate::weapon_sounds::WeaponSounds,
    pub powers: crate::force_fx::Setup,
    pub hud: crate::hud::HudSetup,
    /// The creatures that play may make in the first module, from its plan
    /// (`made::Forecast`). A stage that no plan installs has none.
    pub forecast: Option<crate::made::Forecast>,
}

/// The party's bodies (body, head) the seats take in turn until the party
/// table (I19) picks them: the same on every machine, so a joined player
/// draws each seat as its host does. Only `--body roster` and a seat with
/// no persona in a K1 game take them (`ROSTER_TSL` in a TSL game).
pub const ROSTER: [(&str, &str); 6] = [
    ("p_carthbb", "p_carthh"),
    ("p_bastilabb", "p_bastilah"),
    ("p_candbb", "p_candh"),
    ("p_missionbb", "p_missionh"),
    ("p_joleebb", "p_joleeh"),
    ("p_juhanibb", "p_juhanih"),
];

/// TSL's party bodies (body, head), the seats without a persona take in
/// turn in a TSL game: K1's are not all in TSL's files (no Canderous).
pub const ROSTER_TSL: [(&str, &str); 7] = [
    ("p_attonbb", "p_attonh"),
    ("p_kreiabb", "p_kreiah"),
    ("p_baodurbb", "p_baodurh"),
    ("p_mirabb", "p_mirah"),
    ("p_visasbb", "p_visash"),
    ("p_handmaidenbb", "p_handmaidenh"),
    ("p_disciplebb", "p_discipleh"),
];

/// The party bodies a seat without a persona takes: its game's, only those
/// whose body and head the install has (all of them when none are found,
/// so the missing model is still the one named).
fn stand_ins(resolver: Option<&Resolver>) -> Vec<(&'static str, &'static str)> {
    let Some(resolver) = resolver else {
        return ROSTER.to_vec();
    };
    let party: &[(&str, &str)] = match resolver.game {
        Game::Kotor2 => &ROSTER_TSL,
        _ => &ROSTER,
    };
    let has = |name: &str| resolver.find(name, fmt_odyssey::ResType::MDL).is_some();
    let found: Vec<_> = party
        .iter()
        .copied()
        .filter(|&(body, head)| has(body) && has(head))
        .collect();
    if found.is_empty() {
        party.to_vec()
    } else {
        found
    }
}

/// `ROSTER` as the options take it.
pub fn roster() -> Vec<(String, String)> {
    ROSTER
        .iter()
        .map(|&(body, head)| (body.to_string(), head.to_string()))
        .collect()
}

/// The seats' bodies from `--body` and `--head` (comma lists): none (each
/// seat's persona's) without; `roster` for the party's bodies; `ja` for
/// JA's own model; a roster body without a head takes its own. A head of
/// `none` leaves the head out, for a body with its own, such as Malak's.
pub fn bodies(body: &str, head: &str) -> Result<Vec<(String, String)>, String> {
    if body.is_empty() {
        return Ok(Vec::new());
    }
    if body.eq_ignore_ascii_case("roster") {
        return Ok(roster());
    }
    let mut heads = head.split(',').map(str::trim).filter(|h| !h.is_empty());
    body.split(',')
        .map(str::trim)
        .map(|body| {
            let ja = body.eq_ignore_ascii_case("ja");
            let head = heads.next().map(str::to_string).or_else(|| {
                let roster = ROSTER.iter().find(|(b, _)| b.eq_ignore_ascii_case(body));
                if ja {
                    Some(String::new())
                } else {
                    roster.map(|(_, head)| head.to_string())
                }
            });
            let head = head.ok_or(format!("--body {body}: name its head with --head"))?;
            Ok((body.to_string(), head))
        })
        .collect()
}

/// A seat's body to draw: its body and head models (`ja`: JA's own), the
/// texture its body wears (`appearance.2da`'s, by the armour worn), and
/// the metres its walk and run cycles cover (`gait`).
#[derive(Debug, Clone, PartialEq)]
pub struct Wear {
    pub body: String,
    pub head: String,
    /// The texture its head wears for its alignment (`creature::align`).
    pub head_texture: Option<String>,
    pub texture: Option<String>,
    /// The model worn on the head (`headgear`), hung on its `gogglehook`.
    pub headgear: Option<String>,
    pub strides: [f32; 2],
    /// Vertical look limit (`appearance.2da`'s `head_arc_v`), if present.
    pub head_arc_v: Option<f32>,
    /// The env map its body and head are drawn with.
    pub envmap: asset_odyssey::creature::EnvMap,
}

/// The strides of a body `appearance.2da` does not give: a man's.
pub const STRIDES: [f32; 2] = [1.813, 3.96];

/// Each seat's body: `--body`'s, the seats taking them in turn; else each
/// seat's persona dressed in its body armour (`sim::persona::dressed`) for
/// its alignment in KOTOR 2 (`tsl`) or KOTOR, a party body for a seat
/// without one.
fn wears(
    named: &[(String, String)],
    (snapshot, tsl): (&sim::Snapshot, bool),
    seats: u8,
    resolver: Option<&Resolver>,
) -> Result<Vec<Wear>, String> {
    let count = usize::from(seats.max(1));
    let mut tables = asset_odyssey::tables::Tables::default();
    if !named.is_empty() {
        return Ok(named
            .iter()
            .take(count)
            .map(|(body, head)| Wear {
                body: body.clone(),
                head: head.clone(),
                head_texture: None,
                texture: None,
                headgear: None,
                strides: STRIDES,
                head_arc_v: None,
                envmap: Default::default(),
            })
            .collect());
    }
    let stand_ins = stand_ins(resolver);
    // Headgear as worn: a seat's player's choice to hide it is the
    // wardrobe's, in its first frame (`wardrobe`).
    (0..seats.max(1))
        .map(|seat| {
            let worn = resolver
                .zip(crate::headgear::seat_look(
                    snapshot,
                    (sim::Seat(seat), tsl),
                    &|_| false,
                ))
                .and_then(|(resolver, worn)| {
                    crate::persona::wear((resolver, (None, None)), &mut tables, worn)
                });
            Ok(worn.unwrap_or_else(|| {
                let (body, head) = stand_ins[usize::from(seat) % stand_ins.len()];
                Wear {
                    body: body.into(),
                    head: head.into(),
                    head_texture: None,
                    texture: None,
                    headgear: None,
                    strides: STRIDES,
                    head_arc_v: None,
                    envmap: Default::default(),
                }
            }))
        })
        .collect()
}

/// What a seat's body is drawn with: the models (body first), their
/// textures and the ones missing, and the body lined up with JA's skeleton
/// (none for JA's own model).
type Body = (
    Vec<Placed>,
    BTreeMap<String, TextureIr>,
    Vec<String>,
    Option<Arc<BodyRig>>,
);

/// What a play scene's body is drawn with, kept to draw it again in each
/// module the player goes to: one for each seat.
#[derive(Clone)]
pub struct BodyScene {
    /// Each seat's models and its weapons among them, as the run loaded.
    pub models: Vec<SeatModels>,
    pub seats: u8,
    /// With every saber shader the blades may use.
    pub textures: BTreeMap<String, TextureIr>,
    pub missing: Vec<String>,
    pub notes: Vec<String>,
    pub label: String,
    /// The JA sabers the KOTOR hilts' blades take after.
    pub sabers: weapons::Sabers,
    /// The seats dressed again in play (`wardrobe`), shared with it.
    pub dressed: Arc<std::sync::Mutex<Redressed>>,
}

/// What each seat wears, and the seats dressed again since the run loaded
/// (`wardrobe`): their models and textures, which the next module's scene
/// is composed with.
#[derive(Default)]
pub struct Redressed {
    pub wears: Vec<Wear>,
    pub models: BTreeMap<u8, SeatModels>,
    pub textures: BTreeMap<String, TextureIr>,
}

/// A seat's models (body, head, any headgear, then the weapons in its
/// hands) and which of them are the weapons in its right and left weapon
/// slots. Each seat's own: a body with headgear has a model more than one
/// without, so its weapons stand elsewhere (a mask worn by one seat and not
/// another, put on, or hidden by its player's choice, `headgear`).
#[derive(Clone)]
pub struct SeatModels {
    pub models: Vec<Placed>,
    pub weapons: [Option<usize>; 2],
    /// Whether each weapon is a lightsaber, `None` when that is not known
    /// (`weapons::arm`).
    pub weapon_sabers: [Option<bool>; 2],
}

/// A module's scene (or none, for the course) with a body for each seat
/// after it, each head hooked to its body, and the course's model last:
/// the scene to draw, and each seat's body's index in it. Every
/// character's weapons are readied to be held, their blades to be lit
/// (`weapons::arm`); a seat's are the weapons hung in its own models
/// (`place_seats`).
pub fn compose(
    module: Option<LoadedScene>,
    body: &BodyScene,
    course: Option<&(ModelIr, Vec<(String, TextureIr)>)>,
) -> (LoadedScene, Vec<usize>) {
    let dressed = body
        .dressed
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut textures = body.textures.clone();
    textures.extend(dressed.textures.clone());
    let mut models = Vec::new();
    let (mut missing, mut missing_models, mut missing_body_textures) =
        (body.missing.clone(), Vec::new(), Vec::new());
    let (mut creature_refusals, mut missing_clips) = (Vec::new(), Vec::new());
    let (mut ambient, mut lit, mut rooms, mut doors, mut creature_views, mut notes) = (
        [0.2; 3],
        false,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        body.notes.clone(),
    );
    let (mut fog, mut cameras, mut cutscene_models, mut stunt_placeables) =
        (None, Vec::new(), BTreeMap::new(), Default::default());
    let mut instance_models = BTreeMap::new();
    let mut lamps = Vec::new();
    let mut sun = None;
    let mut game = None;
    let mut ambient_effects = Vec::new();
    let mut lighting_mode = crate::light_mode::Mode::Off;
    let mut level_data = Arc::new(crate::level_data::LevelData::default());
    let mut area_data = Arc::default();
    let mut pull_backs = Vec::new();
    let mut map = None;
    let mut own_fx = Vec::new();
    let mut grass = None;
    let mut weather = viewer::SceneWeather::default();
    let mut sound = None;
    let mut probes = Default::default();
    let (mut lightmaps, mut baked, mut dark_unlit) = (false, false, false);
    let mut stored_lightmaps = BTreeMap::new();
    let mut unlit_lightmaps = std::collections::BTreeSet::new();
    let mut unlit_room_meshes = BTreeMap::new();
    let (mut water_sdf, mut surroundings, mut look) = (None, None, None);
    let mut builds = crate::area_builds::AreaBuilds::default();
    let mut name = body.label.clone();
    let mut module_provenance = BTreeMap::new();
    // A module's scene comes first: its rooms and doors name their models
    // by index.
    if let Some(module) = module {
        name = format!("{name} in {}", module.name);
        models = module.models;
        textures.extend(module.textures);
        module_provenance = module.images.clone_provenance();
        ambient = module.ambient;
        fog = module.fog;
        cameras = module.cameras;
        cutscene_models = module.cutscene_models;
        stunt_placeables = module.stunt_placeables;
        lit = module.lit;
        rooms = module.rooms;
        own_fx = module.own_fx;
        grass = module.grass;
        weather = module.weather;
        ambient_effects = module.ambient_effects;
        sun = module.sun;
        game = module.game;
        doors = module.doors;
        instance_models = module.instance_models;
        lamps = module.lamps;
        lighting_mode = module.lighting_mode;
        level_data = module.level_data;
        area_data = module.area_data;
        pull_backs = module.pull_backs;
        map = module.map;
        creature_views = module.creature_views;
        for name in module.missing {
            if !missing.contains(&name) {
                missing.push(name);
            }
        }
        missing_models = module.missing_models;
        missing_body_textures = module.missing_body_textures;
        creature_refusals = module.creature_refusals;
        missing_clips = module.missing_clips;
        notes.extend(module.creature_notes);
        sound = module.sound;
        probes = module.probes;
        lightmaps = module.lightmaps;
        baked = module.baked;
        dark_unlit = module.dark_unlit;
        stored_lightmaps = module.stored_lightmaps;
        unlit_lightmaps = module.unlit_lightmaps;
        unlit_room_meshes = module.unlit_room_meshes;
        water_sdf = module.water_sdf;
        surroundings = module.surroundings;
        look = module.look;
        builds = module.builds;
    }
    let mut blades = Vec::new();
    let mut arms = BTreeMap::new();
    for view in &creature_views {
        let held = weapons::arm(
            &mut models,
            &mut blades,
            view.weapons,
            view.weapon_sabers,
            &body.sabers,
            &mut notes,
        );
        arms.insert(Owner::Creature(view.object), held);
    }
    let mut bodies = Vec::new();
    let seated = place_seats(&mut models, &body.models, &dressed, body.seats);
    for (seat, (first, held, seat_sabers)) in (0..).zip(seated) {
        let held = weapons::arm(
            &mut models,
            &mut blades,
            held,
            seat_sabers,
            &body.sabers,
            &mut notes,
        );
        arms.insert(Owner::Seat(seat), held);
        bodies.push(first);
    }
    if let Some((ir, course_textures)) = course {
        for (tex_name, _) in course_textures {
            module_provenance.remove(&tex_name.to_ascii_lowercase());
        }
        textures.extend(course_textures.iter().cloned());
        models.push(Placed {
            is_static: true,
            ..Placed::at(ir.clone(), [0.0; 3])
        });
    }
    let images = crate::scene::SharedImages::default();
    if !module_provenance.is_empty() {
        images.adopt_provenance(module_provenance);
    }
    let scene = LoadedScene {
        loose: None,
        name,
        game,
        models,
        textures,
        images,
        missing,
        missing_body_textures,
        default_envmap: None,
        camera_styles: Default::default(),
        probes,
        lightmaps,
        baked,
        lighting_mode,
        level_data,
        area_data,
        dark_unlit,
        stored_lightmaps,
        unlit_lightmaps,
        unlit_room_meshes,
        water_sdf,
        surroundings,
        look,
        builds,
        entry: None,
        missing_models,
        rooms,
        own_fx,
        instances: 0,
        creatures: 1,
        creature_refusals,
        missing_clips,
        creature_notes: notes,
        weapons: 0,
        ambient,
        fog,
        cameras,
        pull_backs,
        map,
        cutscene_models,
        stunt_placeables,
        lit,
        blades,
        shown: Vec::new(),
        effects: viewer::Effects::default(),
        doors,
        instance_models,
        lamps,
        sun,
        creature_views,
        arms,
        grass,
        weather,
        ambient_effects,
        sound,
    };
    (scene, bodies)
}

/// A seat placed by `place_seats`: its body's model index, its weapons'
/// (right, left), and whether each weapon is a lightsaber (`weapons::arm`).
type Seated = (usize, [Option<usize>; 2], [Option<bool>; 2]);

/// The seats' models put after `models`, one seat after another (at least
/// one): each as it was dressed again (`dressed`), else as the run loaded
/// it (`loaded`, seat by seat), its head, headgear and weapons hooked to
/// its own body. Each seat comes back as a `Seated`.
fn place_seats(
    models: &mut Vec<Placed>,
    loaded: &[SeatModels],
    dressed: &Redressed,
    seats: u8,
) -> Vec<Seated> {
    (0..seats.max(1))
        .map(|seat| {
            let first = models.len();
            let own = dressed
                .models
                .get(&seat)
                .or_else(|| loaded.get(usize::from(seat) % loaded.len().max(1)));
            let Some(own) = own else {
                return (first, [None, None], [None, None]);
            };
            models.extend(own.models.iter().cloned().map(|mut placed| {
                if let Some((on, _)) = &mut placed.hook {
                    *on += first;
                }
                placed
            }));
            (
                first,
                own.weapons.map(|slot| slot.map(|model| first + model)),
                own.weapon_sabers,
            )
        })
        .collect()
}

/// How a scene composes the seats (`kjk sim probes --only "seat
/// models"`), on models made here: a seat dressed again with a model fewer
/// than it loaded with (its mask hidden by its player, issue 228) holds
/// the weapons hung in its own models, not the models where the loaded
/// body had them (once a vibroblade in the right hand and the loaded
/// pistol left hanging there, held by no one); the next seat's body comes
/// after it, and every hook is to its own seat's models.
#[cfg(feature = "probes")]
pub fn seat_probes() -> sim::probe::Checks {
    use asset_odyssey::model::NodeIr;
    use sim::probe::check;
    let model = |name: &str| crate::course::model_of(name, Vec::new());
    let mut body = model("body");
    for hand in weapons::WEAPON_NODES {
        body.nodes.push(NodeIr {
            name: hand.into(),
            parent: Some(0),
            ..body.nodes[0].clone()
        });
    }
    let guns = [Some(model("pistol")), Some(model("vibroblade"))];
    // Body, head, headgear hooked to the head (`viewer::hang_headgear`),
    // then the weapons in the body's hands, as `dress` and `hang` make them.
    let seat = |headgear: bool| {
        let mut models = vec![
            Placed::at(body.clone(), [0.0; 3]),
            Placed {
                hook: Some((0, 0)),
                ..Placed::at(model("head"), [0.0; 3])
            },
        ];
        if headgear {
            models.push(Placed {
                hook: Some((1, 0)),
                ..Placed::at(model("mask"), [0.0; 3])
            });
        }
        let weapons = hang(&mut models, &guns, None);
        SeatModels {
            models,
            weapons,
            weapon_sabers: [None; 2],
        }
    };
    let loaded = [seat(true), seat(true)];
    let mut dressed = Redressed::default();
    dressed.models.insert(0, seat(false));
    let mut models = vec![Placed::at(model("room"), [0.0; 3])];
    let seated = place_seats(&mut models, &loaded, &dressed, 2);
    let name = |index: Option<usize>| {
        index
            .and_then(|i| models.get(i))
            .map(|p| p.ir.name.as_str())
    };
    let held: Vec<[Option<&str>; 2]> = seated.iter().map(|(_, held, _)| held.map(name)).collect();
    let firsts: Vec<usize> = seated.iter().map(|(first, _, _)| *first).collect();
    let bodies_named = firsts
        .iter()
        .all(|&first| name(Some(first)) == Some("body"));
    // Each seat's models hook to its own: from its body to the next's.
    let ends: Vec<usize> = firsts
        .iter()
        .skip(1)
        .copied()
        .chain([models.len()])
        .collect();
    let hooked_home = firsts.iter().zip(&ends).all(|(&first, &end)| {
        models[first..end]
            .iter()
            .filter_map(|placed| placed.hook)
            .all(|(on, _)| (first..end).contains(&on))
    });
    let want = [Some("pistol"), Some("vibroblade")];
    vec![
        (
            "dressed seat holds its own weapons",
            check(
                held.iter().all(|seat| *seat == want),
                format!("each seat's right and left: {held:?}"),
            ),
        ),
        (
            "seats after each other",
            check(
                firsts == [1, 5] && bodies_named && hooked_home,
                format!(
                    "the bodies at {firsts:?} of {} models (a body each: {bodies_named}); every hook to its own seat's: {hooked_home}",
                    models.len()
                ),
            ),
        ),
    ]
}

/// Writes to the log where Jedi Academy's mod folder (Movie Duels) is read
/// from, and each of its archives or `base/`'s that could not be opened.
/// A player's report then says whether the hilts and stances could be
/// read at all.
fn log_ja_mod(discovery: &Discovery, stack: &vfs::ja::JaStack) {
    let note = discovery
        .get(vfs::Game::JediAcademy)
        .and_then(vfs::Install::ja_mod_note);
    match note {
        Some(note) => bevy::log::info!(target: "installs", "{note}"),
        None => bevy::log::info!(target: "installs", "no Jedi Academy mod folder found"),
    }
    for problem in &stack.problems {
        bevy::log::warn!(target: "installs", "Jedi Academy archive not read: {problem}");
    }
}

pub fn load(discovery: &Discovery, options: &Options) -> Result<Loaded, String> {
    load_for(discovery, options, None, crate::stance_sets::wanted())
}

/// A joined player's copy of its host's session. The host decides whether
/// the session has Jedi Academy (`Options::force_stand_in`), so the
/// `jedi_academy` of the guest's own profile does not count.
#[derive(Clone, Copy, Debug)]
pub struct Guest {
    /// How many players the host's module was planned for (I30 P21). It is
    /// `None` on a stage that is no module, such as the proving ground.
    pub players: Option<u8>,
}

/// `load`, for a `guest` when given. The animations hold Movie Duels' stance
/// sets when `sets` is true and they are installed. Every level of the
/// session takes the same animations, so every level holds the same sets.
pub fn load_for(
    discovery: &Discovery,
    options: &Options,
    guest: Option<Guest>,
    sets: bool,
) -> Result<Loaded, String> {
    let script = options.moves.map(Script::parse).transpose()?;
    use crate::launch_times::timed;
    // A profile that draws its characters the Odyssey-native way boots
    // without Jedi Academy (`JaAssets::StandIn`). An explicit session policy
    // (`options.force_stand_in`) or a JA-free replay keeps both simulation and
    // presentation strictly JA-free even when Jedi Academy is installed.
    // The player's own session follows `jedi_academy = false` of its profile
    // the same way. A guest follows its host, and a replay its recording.
    let ja_installed = discovery.get(vfs::Game::JediAcademy).is_some();
    let replay_stand_in = options.replay.as_ref().is_some_and(|recording| {
        recording.ja_free
            || recording
                .installs
                .first()
                .is_some_and(|a| a.digests.anims == sim::motion::AnimTable::stand_in().digest())
    });
    let follows_profile = options.replay.is_none() && guest.is_none();
    let profile_off = follows_profile
        && (options.profile.as_deref()).is_some_and(|loaded| loaded.turns_off_jedi_academy());
    let force_stand_in = options.force_stand_in || replay_stand_in || profile_off;
    // A recording made with Jedi Academy plays with the same mods or not at
    // all, so a mod that needs Jedi Academy refuses it instead of pausing.
    if options.replay.is_some()
        && !force_stand_in
        && let Some(loaded) = &options.profile
    {
        let recorded = loaded.with_jedi_academy(vfs::profile::JediAcademy::On)?;
        crate::installs::check_replay_mods(&recorded.solved_mods, ja_installed)?;
    }
    // The mods that need Jedi Academy pause in a session without it.
    let profile = &crate::profile::for_session(
        options.profile.as_ref(),
        crate::jedi_academy_here(discovery),
        force_stand_in,
    )?;
    let proving_ground_stand_in = !ja_installed
        && options.replay.is_none()
        && options.save.is_none()
        && options.story.is_none()
        && options.stage == "course";
    let odyssey_profile =
        !crate::installs::ja_required_with_modes(profile.as_deref(), &options.combat_modes);
    let ja_assets = session::odyssey_anim::JaAssets::plan_for(
        ja_installed,
        odyssey_profile || proving_ground_stand_in,
        force_stand_in,
    );
    if ja_assets == session::odyssey_anim::JaAssets::Missing {
        return Err(if force_stand_in {
            "this session requires Classic KOTOR mode, which is not available in this build or profile".to_string()
        } else {
            "Jedi Academy is required by the active profile or build, and no Jedi Academy install was found".to_string()
        });
    }
    let stand_in = ja_assets == session::odyssey_anim::JaAssets::StandIn;
    let stack = &if stand_in {
        if proving_ground_stand_in && !odyssey_profile {
            bevy::log::info!(
                target: "installs",
                "Jedi Academy is not installed: proving ground runs on stand-ins"
            );
        } else if ja_installed && profile_off {
            bevy::log::info!(
                target: "installs",
                "Jedi Academy is off in the profile: Classic KOTOR runs on stand-ins"
            );
        } else if ja_installed && force_stand_in {
            bevy::log::info!(
                target: "installs",
                "JA-free session policy active: running strictly on stand-ins"
            );
        } else {
            bevy::log::info!(
                target: "installs",
                "Jedi Academy is not installed: Classic KOTOR runs on stand-ins"
            );
        }
        vfs::ja::JaStack {
            pk3s: Vec::new(),
            folders: Vec::new(),
            problems: Vec::new(),
        }
    } else {
        timed("ja/archives", || viewer_ja::stack(discovery))?
    };
    if !stand_in {
        log_ja_mod(discovery, stack);
    }
    // The sim is built from JA's own files alone (`Files::base`): a mod
    // folder (Movie Duels) lends the view its hilts and stances, nothing
    // more.
    let own = Files::base(stack);
    let all = Files::new(stack);
    let (glm, gla, cfg, anims) = if stand_in {
        (
            stand_in_glm(),
            asset_ja::default_gla(stage::JA_BODY),
            AnimationConfig::default(),
            sim::motion::AnimTable::stand_in(),
        )
    } else {
        let (glm, gla, gla_path) = timed("ja/body and skeleton", || {
            viewer_ja::glm_and_gla(&own, stage::JA_BODY)
        })?;
        let cfg = viewer_ja::animation_cfg(&own, &gla_path)?;
        let anims = timed("ja/animation table", || stage::anim_table(&own, &gla, &cfg))?;
        (glm, gla, cfg, anims)
    };
    // With Movie Duels, its stance sets in the sim, and their frames lent
    // to the view's skeleton at the same numbers as to the sim's.
    let (anims, gla) = if sets && !stand_in && crate::stance_sets::wanted() {
        let (anims, lent, note) = timed("ja/stance sets", || {
            stage::with_stance_sets(anims, &all, &gla, &cfg)
        });
        bevy::log::info!(target: "stance_sets", "{note}");
        (anims, lent.unwrap_or(gla))
    } else {
        (anims, gla)
    };
    let replay = options.replay.as_ref();
    let saved = options
        .save
        .map(|save| {
            let place = save.snapshot.place.as_ref();
            let place = place.ok_or("the save was not made in a module")?;
            let rate = sim::TickRate::new(save.hz).ok_or(format!("the save's {} Hz", save.hz))?;
            Ok::<_, String>((save, place.module.as_str(), rate))
        })
        .transpose()?;
    // A save does not fix the session's seats (I31): it holds those asked
    // for, and guests take the save's companions.
    // The players a story has keep their seats, as a save's do.
    let story_seats = options.story.map(saves::Story::seats);
    let seats = match (replay, saved, story_seats) {
        (Some(recording), ..) => recording.start.seats(),
        (None, Some((save, ..)), _) => save.seats_for(options.seats),
        (None, None, Some(own)) => options.seats.max(own),
        (None, None, None) => options.seats,
    };
    if options.seat >= seats {
        return Err(format!(
            "--seat {}: the recording has {seats} seats",
            options.seat
        ));
    }
    // The rig lives as long as the run.
    let gla: &'static fmt_ja::ghoul2::Gla = Box::leak(Box::new(gla));
    let sandbox_resume = if let Some((save, module, _)) = saved
        && save.script.sandbox.is_some()
    {
        let place = save
            .snapshot
            .place
            .as_ref()
            .ok_or("The Sandbox save does not say which area to load.")?;
        let game = vfs::Game::from_key(&place.game)
            .ok_or("The Sandbox save does not say which KOTOR game it is for.")?;
        let destination = ui::sandbox::destination_for_module(
            module,
            save.script
                .sandbox
                .as_ref()
                .and_then(|s| s.arrival.as_deref()),
        )
        .ok_or("The saved area is not available in Sandbox.")?;
        Some(format!(
            "{}{}/{}",
            crate::stage::SANDBOX_PREFIX,
            game.key(),
            destination.id
        ))
    } else {
        None
    };
    let (stage_name, arrive) = match (replay, saved, options.story) {
        (Some(recording), ..) => (recording.level.name.as_str(), options.arrive),
        (None, Some((_, module, _)), _) => (sandbox_resume.as_deref().unwrap_or(module), None),
        (None, None, Some(story)) => (story.place.module.as_str(), None),
        (None, None, None) => (options.stage, options.arrive),
    };
    // The KOTOR stage (the module's plan and scene) and JA's rig, effects
    // and sounds need nothing of each other: they load side by side.
    // A new stage's module is planned for the host alone, whoever joins
    // later (I30 P21: a guest counts from the next module planned); a
    // save's for the players its module was planned for; a joined player's
    // for the host's count.
    let players = guest.and_then(|guest| guest.players).unwrap_or_else(|| {
        replay
            .map(|recording| &recording.start)
            .or(saved.map(|(save, ..)| &save.snapshot))
            .and_then(|start| start.place.as_ref())
            .map(|place| place.players)
            .or(story_seats)
            .unwrap_or(1)
    });
    let active_rules = profile
        .as_ref()
        .map(|loaded| Arc::clone(&loaded.rules))
        .unwrap_or_else(|| Arc::new(rules::RuleBook::defaults()));
    let (stage, ja) = std::thread::scope(|scope| {
        let profile = profile.as_deref();
        let bake = options.bake.as_deref();
        let combat_modes = &options.combat_modes;
        let stage_anims = Arc::new(anims.clone());
        let stage = scope.spawn(move || {
            timed("kotor stage", || {
                Stage::named_with_profile_and_modes(
                    discovery,
                    stage_name,
                    arrive,
                    stage_anims,
                    true,
                    seats,
                    players,
                    profile,
                    bake,
                    combat_modes,
                )
            })
        });
        let ja = load_ja([&own, &all], &cfg, &glm, gla, (options.quirks, stand_in));
        (stage.join().expect("the stage's thread does not panic"), ja)
    });
    let mut stage = stage?
        .with_factions(options.hostile, options.allies)
        .with_sheet(options.sheet)
        .with_guests(options.guests)
        .with_odyssey_only(replay.map_or(stand_in && odyssey_profile, |r| r.ja_free));
    // Walk mode takes the module's scripts and fights away before the
    // first install.
    if crate::walk::on() {
        stage = crate::walk::stage(stage);
    }
    let Ja {
        rig,
        sabers,
        blade_textures,
        mut effects,
        powers,
        blades,
        mut sounds,
        notes: ja_notes,
    } = ja?;
    let mut notes = vec![format!(
        "stage {}; BOTH_ROLL_F held {} ms",
        stage.name,
        anims.get(sim::motion::Anim::BOTH_ROLL_F).length_ms()
    )];
    notes.extend(ja_notes);
    if !stand_in && let Some(installer) = stage.installer.as_ref() {
        let ambient = crate::ambient_fx::names(Some(installer.level_data()));
        if !ambient.is_empty() {
            let extra_fx = crate::fight_effects::load(&own, &ambient, &[], &mut notes);
            let extra_sounds: Vec<String> = extra_fx.sounds().map(String::from).collect();
            if !extra_sounds.is_empty() {
                sounds.extend(crate::sound::load(&own, extra_sounds, &mut notes));
            }
            effects.extend(extra_fx);
        }
    }
    // KOTOR 1 for the bodies and the weapons (JA's own body on the course
    // goes without both).
    // The module stage's installer has the base layers open already.
    let base = timed("kotor resolver", || match &stage.installer {
        Some(installer) => installer.base_resolver().cloned(),
        None => match profile
            .as_deref()
            .filter(|loaded| loaded.profile.game == Game::Kotor1)
        {
            Some(loaded) => {
                crate::installs::open_with_profile(discovery, Game::Kotor1, loaded, None)
                    .and_then(|install| install.base().cloned())
            }
            None => viewer::resolver(discovery, Game::Kotor1, None),
        },
    });
    // Through the first module's archives, as the armory and the wardrobe
    // read later (a module's own armour, body or weapon).
    let mut resources = ModuleResolver::new(
        base.as_ref().ok().cloned().map(Arc::new),
        stage.installer.clone(),
    );
    resources.enter(stage.level.name());
    let resolver = resources
        .get()
        .ok_or_else(|| base.err().unwrap_or_else(String::new));
    let mut cache = BTreeMap::new();
    let weapon_models = timed("weapons", || match &resolver {
        Ok(resolver) => weapons::sheet_models(resolver, &mut cache, &options.sheet, &[None, None]),
        Err(_) => Ok([None, None]),
    })?;
    if let Some(recording) = replay {
        recording.check_level(&stage.level).map_err(|error| {
            if stand_in && !recording.ja_free {
                format!(
                    "this replay was recorded with Jedi Academy and requires Jedi Academy to play back ({error})"
                )
            } else {
                error
            }
        })?;
    }
    let (mut world, first) = match (replay, saved, options.story) {
        (Some(recording), ..) => {
            let mut world = sim::SimWorld::from_snapshot_with_rules(
                &recording.start,
                stage.level.clone(),
                Arc::clone(&active_rules),
            )
            .map_err(|error| error.to_string())?;
            world.set_script_state(recording.script.clone());
            (world, None)
        }
        (None, Some((save, ..)), _) => {
            let made = from_save(save, &stage.level, seats, None, Arc::clone(&active_rules));
            if let (Err(why), Some(inexact)) = (&made, options.inexact) {
                inexact(why);
            }
            let (world, first) = made?;
            (world, Some(first))
        }
        (None, None, Some(story)) => {
            let search = stage
                .installer
                .as_deref()
                .map(crate::lifecycle::ItemSearch::new);
            let (world, first) = from_story(story, &stage.level, seats, search.as_ref())?;
            (world, Some(first))
        }
        (None, None, None) => {
            // A stage whose module no plan installs (a Jedi Academy
            // level's) arrives at the place asked for: its module's entry
            // is moved there.
            let at_entry = (options.at)
                .filter(|_| stage.plan.is_none())
                .and_then(|at| Some((at, stage.level.module()?.as_ref().clone())));
            if let Some((at, module)) = at_entry {
                let entry = sim::module::Spot {
                    position: at.soles,
                    yaw: at.facing,
                };
                stage.level = stage
                    .level
                    .clone()
                    .with_module(sim::module::ModuleData { entry, ..module });
            }
            let at_entry =
                (options.at).is_some() && stage.plan.is_none() && stage.level.module().is_some();
            let (world, first) = stage.world_with_rules(1, Arc::clone(&active_rules))?;
            let mut world =
                stage::with_followers(world, options.followers, stage.installer.as_deref())?;
            crate::by_hand::set_globals(&mut world, options.globals);
            crate::by_hand::set_quests(&mut world, options.quests);
            if options.gold.is_some() || options.xp.is_some() {
                let mut state = world.script_state().clone();
                if let Some(gold) = options.gold {
                    state.gold = gold;
                }
                if let Some(xp) = options.xp {
                    state.xp.insert(sim::inventory::PARTY, xp);
                }
                world.set_script_state(state);
            }
            crate::by_hand::give_items(&mut world, options.items)?;
            // The arena's player carries every item K1 has (`arena::gear`), the
            // saber in hand unless its sheet holds a blaster (`--class
            // soldier@ROW`). Of an item that `--item` or `--equip` names, the
            // player has as many as these options say.
            let blaster = options.sheet.weapons[0]
                .is_some_and(|w| matches!(w.delivery, sim::combat::Delivery::Blaster(_)));
            if let Some(library) = world.level().scripts().cloned()
                && world.level().arena_rules().is_some()
            {
                let named: Vec<&str> = options
                    .items
                    .iter()
                    .map(|(name, _)| name)
                    .chain(options.equip)
                    .map(String::as_str)
                    .collect();
                let mut gear = crate::arena::gear(&library, &named);
                if options.made.is_some() && crate::stage::sandbox_destination(stage_name).is_some()
                {
                    gear.retain(|(template, _)| template != sim::inventory::TOOL_BLASTER);
                }
                crate::by_hand::give_items(&mut world, &gear)?;
                if crate::stage::sandbox_destination(stage_name).is_none() {
                    // The guns `--class soldier@ROW,ROW` names, drawn in hand
                    // (`Library::gun_of_row`).
                    let slots = [
                        sim::inventory::slots::RIGHT_WEAPON,
                        sim::inventory::slots::LEFT_WEAPON,
                    ];
                    let guns: Vec<(&str, u8)> = options
                        .sheet
                        .weapons
                        .iter()
                        .zip(slots)
                        .filter_map(|(weapon, slot)| {
                            let row = weapon
                                .filter(|w| {
                                    matches!(w.delivery, sim::combat::Delivery::Blaster(_))
                                })?
                                .base_item;
                            Some((library.gun_of_row(row)?, slot))
                        })
                        .collect();
                    if !guns.is_empty() {
                        world.wear_new_items(sim::Seat(0), &guns)?;
                    }
                }
            }
            if world.level().arena_rules().is_some()
                && !blaster
                && (crate::stage::sandbox_destination(stage_name).is_none()
                    || (options.made.is_none() && options.save.is_none()))
            {
                world.wear_new_items(sim::Seat(0), &crate::arena::sabers(&options.sheet))?;
            }
            // A companion talked to (`--party`) is there once it joins; any
            // other is talked to first, as before.
            let talk_later = !options.party.is_empty();
            if let Some(at) = options.at.filter(|_| !at_entry) {
                crate::by_hand::place(&mut world, at)?;
            }
            if let Some(talk) = options.talk.as_ref().filter(|_| !talk_later) {
                crate::by_hand::talk_to(&mut world, talk, options.at)?;
            }
            crate::by_hand::queue_scripts(&mut world, options.scripts)?;
            if let Ok(resolver) = &resolver {
                notes.extend(crate::persona::start(
                    &mut world,
                    resolver,
                    seats,
                    &options.bodies,
                    options.made,
                )?);
            }
            if crate::stage::sandbox_destination(stage_name).is_some()
                && let Some(library) = world.level().scripts().cloned()
            {
                let xp = library.classes().max_level_xp();
                let mut state = world.script_state().clone();
                state.set_xp(sim::inventory::PARTY, xp);
                let mut sandbox = sim::sandbox::State {
                    arrival: crate::stage::sandbox_destination(stage_name)
                        .and_then(|(_, destination)| destination.arrival)
                        .map(str::to_owned),
                    ..Default::default()
                };
                if let Some(crate::persona::Made::Saved(save)) = options.made
                    && let Some(source) = save.snapshot.own(sim::Seat(0))
                    && let Some(target) = world.snapshot().own(sim::Seat(0))
                {
                    if let Some(&points) = save.script.unspent.get(&source.id.0) {
                        state.unspent.insert(target.id.0, points);
                    }
                    if let Some(history) = save
                        .script
                        .sandbox
                        .as_ref()
                        .and_then(|sandbox| sandbox.levels.get(&source.id.0))
                    {
                        sandbox.levels.insert(target.id.0, history.clone());
                    }
                }
                state.sandbox = Some(sandbox);
                world.set_script_state(state);
                if options.made.is_some()
                    && library.items().get(sim::inventory::TOOL_BLASTER).is_some()
                {
                    if matches!(options.made, Some(crate::persona::Made::Desc(_)))
                        && let Some((game, _)) = crate::stage::sandbox_destination(stage_name)
                    {
                        let pistol = crate::sandbox::pistol_template(game == vfs::Game::Kotor2);
                        world.wear_new_item(
                            sim::Seat(0),
                            pistol,
                            sim::inventory::slots::RIGHT_WEAPON_2,
                        )?;
                    }
                    world.wear_new_item(
                        sim::Seat(0),
                        sim::inventory::TOOL_BLASTER,
                        sim::inventory::slots::RIGHT_WEAPON,
                    )?;
                }
            }
            crate::by_hand::party(&mut world, options.party, stage.installer.as_deref())?;
            if let Some(talk) = options.talk.as_ref().filter(|_| talk_later) {
                crate::by_hand::talk_to(&mut world, talk, options.at)?;
            }
            (world, first)
        }
    };
    if profile.is_some() {
        world.set_rules(Arc::clone(&active_rules));
    }
    let bodies_started = std::time::Instant::now();
    let tsl = world.level().game() == sim::combat::passive::Game::Tsl;
    let wears = wears(
        &options.bodies,
        (&world.snapshot(), tsl),
        seats,
        resolver.as_deref().ok(),
    )?;
    let (mut textures, mut missing) = (BTreeMap::new(), Vec::new());
    let (mut seat_models, mut body_rigs) = (Vec::new(), Vec::new());
    let weapon_sabers = crate::weapons::sheet_lightsabers(&options.sheet);
    let mut made = crate::loose_parts::Wearables::in_play();
    let stand_in_body = stage.name == "course" && resolver.is_err() && options.bodies.is_empty();
    for wear in &wears {
        let ja = wear.body.eq_ignore_ascii_case("ja");
        let (mut body_models, found, lost, body_rig): Body = if ja || stand_in_body {
            let skin = viewer_ja::skin_beside(&own, stage::JA_BODY);
            let ir = asset_ja::model(&glm, gla, &skin);
            let models = vec![Placed::at(ir, stage.spawn)];
            let (textures, missing) =
                viewer_ja::textures(&own, &viewer_ja::scene_textures(&models));
            (models, textures, missing, None)
        } else {
            let resolver = resolver.as_ref().map_err(Clone::clone)?;
            kotor_body(
                resolver,
                (&mut cache, &mut made),
                wear,
                &rig,
                &stage,
                &mut notes,
            )?
        };
        textures.extend(found);
        missing.extend(lost);
        // The sheet's weapons in the body's hands (hung again as the sheet
        // holds them once the player is drawn, `cast`).
        let held = hang(
            &mut body_models,
            &weapon_models,
            (ja || stand_in_body).then_some(&rig.hands),
        );
        if let Ok(resolver) = &resolver {
            let held_models = held.iter().flatten().map(|&model| &body_models[model]);
            let (found, lost) = viewer::textures(resolver, held_models);
            textures.extend(found);
            missing.extend(lost);
        }
        seat_models.push(SeatModels {
            models: body_models,
            weapons: held,
            weapon_sabers,
        });
        body_rigs.extend(body_rig);
    }
    crate::launch_times::record("bodies", bodies_started.elapsed().as_secs_f64() * 1000.0);
    // The seats take the KOTOR bodies' rigs in turn
    // (`PlayViewSetup::body_rigs`); JA's own model has none.
    let ja = |wear: &Wear| wear.body.eq_ignore_ascii_case("ja");
    if wears.iter().any(ja) && !wears.iter().all(ja) {
        return Err("--body: ja and KOTOR bodies do not mix".to_string());
    }
    textures.extend(blade_textures.clone());
    let resolver = resolver.ok();
    let weapon_sounds = crate::weapon_sounds::WeaponSounds::read(resolver.as_deref());
    timed("kotor sounds", || {
        let files = weapon_sounds.files();
        let (ui_tokens, _, _) = resolver.as_deref().map_or_else(
            || {
                (
                    std::sync::Arc::clone(ui::tokens::UiTokens::embedded()),
                    Vec::new(),
                    Vec::new(),
                )
            },
            ui::tokens::UiTokens::layer_from_vfs,
        );
        let ui_resrefs = crate::ui_sounds::resrefs(&ui_tokens);
        let resrefs = crate::power_fx::kotor_sounds()
            .into_iter()
            .chain(crate::blade_fx::KOTOR_SABER_SOUNDS)
            .chain(["cb_ls_hithard1", "cb_ls_hithard2"])
            .chain(ui_resrefs.iter().map(String::as_str))
            .chain(files.iter().map(String::as_str));
        sounds.load_kotor(
            resolver.as_deref(),
            &resrefs.collect::<Vec<_>>(),
            &mut notes,
        );
        wire_kotor_sound_fallbacks(&mut sounds, &weapon_sounds);
    });
    let armory = crate::armory::Setup {
        resources,
        sabers: sabers.clone(),
        blade_textures: blade_textures.clone(),
        composed: options.sheet,
    };
    let base_cast = world.script_state().sandbox.is_some();
    let made = crate::made::Setup {
        base_cast,
        prop_sources: if base_cast {
            crate::sandbox::props(tsl)
        } else {
            Default::default()
        },
        installer: stage.installer.clone(),
        sabers: sabers.clone(),
        blade_textures,
    };
    let label: Vec<&str> = wears.iter().map(|wear| wear.body.as_str()).collect();
    let body = BodyScene {
        models: seat_models,
        seats,
        textures,
        missing,
        notes,
        label: format!("play {}", label.join(", ")),
        sabers,
        dressed: Arc::new(std::sync::Mutex::new(Redressed {
            wears: wears.clone(),
            ..Redressed::default()
        })),
    };
    let wardrobe = crate::wardrobe::Setup {
        resources: armory.resources.clone(),
        dressed: body.dressed.clone(),
        weapons: weapon_models,
        weapon_sabers,
        named: !options.bodies.is_empty(),
    };
    let (scene, bodies) = compose(
        stage.scene.take().map(|scene| *scene),
        &body,
        stage.model.as_ref(),
    );
    let level = stage.level.clone();
    // A save's player looks where it looked when saved (the camera too).
    let yaw = saved
        .and_then(|(save, ..)| save.snapshot.own(sim::Seat(0))?.player)
        .map_or(stage.yaw, |player| player.view[1]);
    let resolved_profile = stage
        .installer
        .as_ref()
        .and_then(|installer| installer.loaded_profile().cloned().map(Arc::new))
        .or_else(|| profile.clone());
    let odyssey_driver = stand_in
        || crate::installs::presentation_odyssey_driver_with_modes(
            resolved_profile.as_deref(),
            level.combat_modes(),
        );
    let mut mod_inputs = resolved_profile
        .as_ref()
        .map_or_else(session::mod_hooks::ModInputs::default, |loaded| {
            loaded.inputs.clone()
        });
    let tsl = level.module().is_some_and(|m| m.game == "tsl");
    mod_inputs.merge_combat_modes(level.combat_modes(), tsl);
    if level.odyssey_only() {
        mod_inputs.lock_odyssey_modes();
    }
    let sim = SimSetup {
        setup: sim::determinism::Setup {
            world: sim::WorldConfig {
                seed: 1,
                seats,
                wanderers: 0,
                spawn: stage.spawn,
                yaw,
                sheet: stage.sheet,
                guests: stage.guests,
            },
            rate: saved.map_or_else(sim::TickRate::default, |(.., rate)| rate),
            pilot: 7,
        },
        level: level.clone(),
        driver: Driver::Player(script),
        aim: options.aim.map(str::to_string),
        recording: options.replay.clone(),
        world: Some(world),
        lifecycle: stage.installer.clone().map(|installer| Lifecycle {
            installer,
            body: Some(Arc::new(body)),
            first,
        }),
        net: crate::sim_host::Net::Solo,
        seat: sim::Seat(options.seat),
        step_policy: crate::sim_host::StepPolicy::from_env(),
        rules: active_rules,
        mod_inputs,
        view_profile: resolved_profile,
    };
    let view = PlayViewSetup {
        bodies,
        seats,
        rig,
        body_rigs,
        trace: options.trace.map(std::path::Path::to_path_buf),
        level,
        camera: options.camera,
        armory,
        made,
        wardrobe,
        sim_blades: options.sim_blades,
        audit_log: None,
        wields: crate::stance::Wields::read(resolver.as_deref()),
        odyssey_driver,
        ja_available: ja_assets.ja_available(),
    };
    let stage_game = if stage.level.game() == sim::combat::passive::Game::Tsl {
        Game::Kotor2
    } else {
        Game::Kotor1
    };
    let hud = timed("hud", || {
        crate::hud::load(discovery, stage_game, stage.installer.clone())
    });
    let forecast = (stage.plan.as_ref())
        .map(|plan| crate::made::Forecast::new(stage.level.name(), plan.facts.made.clone()));
    crate::launch_times::mark("loaded");
    Ok(Loaded {
        scene,
        sim,
        view,
        effects,
        sounds,
        blades,
        weapons: weapon_sounds,
        powers,
        hud,
        forecast,
    })
}

/// The world going on from `save` in `level` (its module's, planned), for
/// `seats`, numbered from `tick` when given (`sim::Save::world`), logged as
/// `saves … loaded` with its tick, its hash and the whole save's (the world
/// made again and saved again: the save itself when the load changed
/// nothing, while one without a roster gains its module's);
/// and the announcement of its module, as if just installed: guests plan
/// it. The menu's load and the reload after the party fell (`sim_host`).
pub(crate) fn from_save(
    save: &sim::Save,
    level: &sim::Level,
    seats: u8,
    tick: Option<u64>,
    rules: Arc<rules::RuleBook>,
) -> Result<(sim::SimWorld, sim::Announcement), String> {
    if let Some(restamp) = save.restamp(level)? {
        bevy::log::warn!(target: "save-migrate", "{restamp}");
    }
    let diff = save.diff_mods(level);
    if !diff.removed.is_empty() {
        bevy::log::warn!(
            target: "save-migrate",
            "sim mods absent from active profile (component rows stripped, authority KV kept dormant): {:?}",
            diff.removed
        );
    }
    if !diff.upgraded.is_empty() {
        bevy::log::info!(
            target: "save-migrate",
            "upgrading {} mod state schema(s) before load",
            diff.upgraded.len()
        );
    }
    let mut world = save.world_with_rules(level, seats, tick, rules)?;
    for gone in world.stances_gone() {
        bevy::log::warn!(
            target: "save-migrate",
            "the stance set {gone} is gone or has other frames on this machine, so no fighter plays it"
        );
    }
    for gone in world.powers_gone() {
        bevy::log::warn!(
            target: "save-migrate",
            "Force power {gone:?} is absent from the current mods and was cleared from saved sheets/bars"
        );
    }
    for gone in world.feats_gone() {
        bevy::log::warn!(
            target: "save-migrate",
            "feat {gone:?} is absent from the current mods and was cleared from saved sheets/items"
        );
    }
    for gone in world.components_gone() {
        bevy::log::warn!(target: "save-migrate", "{gone}");
    }
    if let Some(report) = world.reconciled() {
        bevy::log::warn!(target: "save-migrate", "{report}");
        for snap in &report.snaps {
            bevy::log::warn!(target: "save-migrate", "{snap}");
        }
    }
    for line in world.dropped_code() {
        bevy::log::warn!(target: "save-migrate", "{line}");
    }
    let again = sim::Save {
        hz: save.hz,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    bevy::log::info!(
        target: "saves",
        tick = again.snapshot.tick,
        seats = again.snapshot.seats(),
        hash = %again.snapshot.hash(),
        save = %blake3::hash(&again.encode()),
        "loaded"
    );
    let first = sim::Announcement::new(level, None, &again.snapshot)
        .ok_or("the save was not made in a module")?;
    Ok((world, first))
}

/// The world `story` restores in `level` (its module's, planned) for
/// `seats` (`saves::Story::restore`), what it lost logged as `save-migrate`
/// lines, and the announcement of its module, as if just installed.
fn from_story(
    story: &saves::Story,
    level: &sim::Level,
    seats: u8,
    search: Option<&crate::lifecycle::ItemSearch>,
) -> Result<(sim::SimWorld, sim::Announcement), String> {
    let items = |template: &str| search.and_then(|search| search.facts(template));
    let (mut world, lost) = story.restore(level, seats, &items)?;
    bevy::log::warn!(
        target: "save-migrate",
        build = story.build,
        lost = lost.len(),
        "restored from the save's story"
    );
    for line in &lost {
        bevy::log::warn!(target: "save-migrate", "{line}");
    }
    let first = sim::Announcement::new(level, None, &world.snapshot())
        .ok_or("the story was not made in a module")?;
    Ok((world, first))
}

/// JA's side of a run: the rig, the sabers, every saber colour's blade
/// textures, the combat effects, the powers' and blades' effects and their
/// sounds, and what could not be read.
struct Ja {
    rig: Rig,
    sabers: weapons::Sabers,
    blade_textures: BTreeMap<String, TextureIr>,
    effects: crate::fight_effects::Setup,
    powers: crate::force_fx::Setup,
    blades: crate::blade_fx::Setup,
    sounds: crate::sound::Bank,
    notes: Vec<String>,
}

/// The JA body of a session without Jedi Academy
/// (`JaAssets::StandIn`): no surfaces, and the one bone of
/// `asset_ja::default_gla`.
fn stand_in_glm() -> Glm {
    Glm {
        name: stage::JA_BODY.to_string(),
        animation: String::new(),
        bone_count: 1,
        surfaces: Vec::new(),
        lods: Vec::new(),
    }
}

/// `[base, all]`: JA's own files, which everything is read from but a
/// mod's hilts and stances, and with the mod folder's over them. Without
/// Jedi Academy (`stand_in`) the files are empty: the sabers are
/// `Sabers::stand_in`, and the effects, powers, blades and sounds that are
/// not found go to the notes.
fn load_ja(
    [files, all]: [&Files; 2],
    cfg: &AnimationConfig,
    glm: &Glm,
    gla: &'static fmt_ja::ghoul2::Gla,
    (quirks, stand_in): (bool, bool),
) -> Result<Ja, String> {
    use crate::launch_times::timed;
    let mut notes = Vec::new();
    if stand_in {
        let sabers = weapons::Sabers::stand_in();
        let rig = Rig {
            gla,
            sequences: BTreeMap::new(),
            ja_sole: crate::viewer_rig::sole_height(glm),
            quirks,
            hands: [None, None],
            sabers: sabers.clone(),
            events: Arc::new(asset_ja::events::Events::default()),
        };
        let blade_textures = weapons::procedural_blade_textures();
        let mut fx_textures = BTreeMap::new();
        let mut fx_blends = BTreeMap::new();
        let flare_name = crate::blade_fx::FLARE.to_ascii_lowercase();
        fx_textures.insert(flare_name.clone(), weapons::stand_in_flare_texture());
        fx_blends.insert(flare_name, crate::viewer::EffectBlend::Add);
        let yellow_glow = crate::viewer::SaberColor::Yellow.glow();
        if let Some(glow) = blade_textures.get(&yellow_glow).cloned() {
            fx_textures.insert(yellow_glow.clone(), glow);
            fx_blends.insert(yellow_glow, crate::viewer::EffectBlend::Add);
        }
        return Ok(Ja {
            rig,
            sabers,
            blade_textures,
            effects: crate::fight_effects::Setup::stand_in(fx_textures, fx_blends),
            powers: crate::force_fx::Setup::default(),
            blades: crate::blade_fx::stand_in(),
            sounds: crate::sound::Bank::default(),
            notes,
        });
    }
    // The view's own choices (`settings::stored`): the JA hilts KOTOR's
    // lightsabers are drawn with.
    let stored = crate::settings::stored();
    let (sabers, hilt_textures) =
        weapons::Sabers::load(files)?.with_hilts([files, all], &stored, &mut notes);
    // The hilts' notes say which hilt each lightsaber is drawn with, or why
    // KOTOR's stays. They go to the log, so a report shows them.
    for note in &notes {
        bevy::log::info!(target: "hilts", "{note}");
    }
    let events = files.read(ANIM_EVENTS).map_or_else(
        || {
            notes.push(format!(
                "{ANIM_EVENTS}: not read; animations play no sounds"
            ));
            asset_ja::events::Events::default()
        },
        |bytes| {
            asset_ja::events::parse(&String::from_utf8_lossy(&bytes), |name| {
                cfg.sequences
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
            })
        },
    );
    let sequences: BTreeMap<String, fmt_ja::animation_cfg::Sequence> = cfg
        .sequences
        .iter()
        .map(|s| (s.name.to_ascii_uppercase(), s.clone()))
        .collect();
    let rig = Rig {
        gla,
        sequences,
        ja_sole: crate::viewer_rig::sole_height(glm),
        quirks,
        hands: ["*r_hand", "*l_hand"].map(|tag| asset_ja::bolt(glm, tag)),
        sabers: sabers.clone(),
        events: Arc::new(events),
    };
    // Unified procedural saber blade, core, and swing-trail textures so JA
    // and JA-free sessions render the exact same artifact-free lightsabers.
    let mut blade_textures = weapons::procedural_blade_textures();
    blade_textures.extend(hilt_textures);
    let named: Vec<&'static str> = crate::blade_fx::EFFECTS
        .iter()
        .copied()
        .chain(crate::dismemberment::EFFECTS)
        .chain(crate::landing_fx::EFFECTS)
        .collect();
    let shaders: Vec<&str> = crate::blade_fx::SHADERS
        .iter()
        .copied()
        .chain(crate::grenade_view::SHADERS.iter().copied())
        .chain(crate::fight_effects::wall_marks::SHADERS.iter().copied())
        .chain(crate::fight_effects::body_marks::TEXTURES.iter().copied())
        .collect();
    let effects = timed("ja/effects", || {
        crate::fight_effects::load(files, &named, &shaders, &mut notes)
    });
    let powers = timed("ja/powers", || crate::force_fx::load(files, &mut notes));
    let blades = timed("ja/blades", || crate::blade_fx::load(files, &mut notes));
    let keyframed = rig.events.torso.iter().chain(&rig.events.legs);
    let names: Vec<String> = crate::fight_effects::sounds()
        .chain(effects.sounds().map(String::from))
        .chain(crate::power_fx::sounds())
        .chain(crate::landing_fx::sounds())
        .chain(crate::ja_footsteps::sounds())
        .chain(blades.sounds())
        .chain(keyframed.flat_map(asset_ja::events::Keyed::names))
        .collect();
    let mut sounds = timed("ja/sounds", || crate::sound::load(files, names, &mut notes));
    sounds.stand_in(crate::power_fx::SELECT, crate::power_fx::CHANGE);
    Ok(Ja {
        rig,
        sabers,
        blade_textures,
        effects,
        powers,
        blades,
        sounds,
        notes,
    })
}

/// Aliases missing Jedi Academy sound paths to KOTOR-native equivalents in
/// `sounds`. A no-op for every clip already loaded from Jedi Academy.
fn wire_kotor_sound_fallbacks(
    sounds: &mut crate::sound::Bank,
    weapons: &crate::weapon_sounds::WeaponSounds,
) {
    // Lightsaber hits and wall / dismemberment sear.
    let hits = [
        weapons
            .column(1, "leather0")
            .unwrap_or_else(|| "k1/cb_ls_hithard1".to_string()),
        weapons
            .column(1, "leather1")
            .unwrap_or_else(|| "k1/cb_ls_hithard2".to_string()),
    ];
    for (i, ja_name) in crate::fight_effects::BLADE_HIT_SOUNDS.iter().enumerate() {
        sounds.stand_in(ja_name, &hits[i % hits.len()]);
    }
    let sears = ["k1/cb_ls_hithard1", "k1/cb_ls_hithard2"];
    for i in 1..=3 {
        sounds.stand_in(
            &format!("sound/weapons/saber/saberhitwall{i}.wav"),
            sears[(i - 1) % sears.len()],
        );
    }
    // Lightsaber swings, blocks, and parries (KOTOR `weaponsounds.2da` row 1).
    let swings: Vec<String> = [
        "swingshort0",
        "swingshort1",
        "swingshort2",
        "swinglong0",
        "swinglong1",
        "swinglong2",
    ]
    .into_iter()
    .filter_map(|col| weapons.column(1, col))
    .collect();
    if !swings.is_empty() {
        for i in 1..=8 {
            sounds.stand_in(
                &format!("sound/weapons/saber/saberhup{i}.wav"),
                &swings[(i - 1) % swings.len()],
            );
        }
    }
    let parries: Vec<String> = ["parry0", "parry1", "clash0", "clash1"]
        .into_iter()
        .filter_map(|col| weapons.column(1, col))
        .collect();
    if !parries.is_empty() {
        for i in 1..=9 {
            sounds.stand_in(
                &format!("sound/weapons/saber/saberblock{i}.wav"),
                &parries[(i - 1) % parries.len()],
            );
        }
        for i in 1..=3 {
            sounds.stand_in(
                &format!("sound/weapons/saber/saberbounce{i}.wav"),
                &parries[(i - 1) % parries.len()],
            );
        }
    }
    // Force casts without JA clips fall back to KOTOR's `v_useforce`.
    for name in [
        "speed.wav",
        "protect.mp3",
        "absorb.mp3",
        "rage.wav",
        "see.wav",
        "distract.wav",
        "lightning.wav",
        "drain.wav",
        "drained.mp3",
        "grip.mp3",
        "protecthit.mp3",
        "jump.mp3",
        "heal.wav",
    ] {
        sounds.stand_in(&format!("sound/weapons/force/{name}"), "k1/v_useforce");
    }
    for i in 1..=3 {
        sounds.stand_in(
            &format!("sound/weapons/force/lightninghit{i}.wav"),
            "k1/v_imp_frcpush",
        );
    }
    // Grenade handling & landings.
    sounds.stand_in(crate::power_fx::SELECT, "k1/gui_click");
    sounds.stand_in("sound/weapons/thermal/charge.wav", "k1/gui_click");
    if let Some(throw_whoosh) = weapons
        .column(0, "swingshort0")
        .or_else(|| swings.first().cloned())
    {
        sounds.stand_in("sound/weapons/thermal/fire.wav", &throw_whoosh);
    }
}

/// The KOTOR clip whose first frame gives the fingers' pose.
const HANDS: &str = "pause1";

/// A KOTOR body and head, retargeted from JA's skeleton, the fingers as
/// the `HANDS` clip holds them.
fn kotor_body(
    resolver: &Resolver,
    (cache, made): (
        &mut BTreeMap<String, Option<ModelIr>>,
        &mut crate::loose_parts::Wearables,
    ),
    wear: &Wear,
    rig: &Rig,
    stage: &Stage,
    notes: &mut Vec<String>,
) -> Result<Body, String> {
    let area_envmap = (stage.scene.as_ref()).and_then(|scene| scene.default_envmap.as_deref());
    let dressed = dress(resolver, (cache, made), wear, (stage.spawn, area_envmap))?;
    notes.push(format!(
        "{}'s hands from {HANDS}: {} finger nodes; out of a fight {:?}",
        wear.body,
        dressed.hold.len(),
        dressed.gait.clips.each_ref().map(Option::is_some)
    ));
    let Dressed {
        models,
        textures,
        missing,
        hold,
        gait,
        acted,
        loose,
        head_arc_v,
        head_rigid,
    } = dressed;
    let body_rig = BodyRig::new(&models[0].ir, rig, hold)
        .walking(gait)
        .with_acted(acted)
        .wearing(loose)
        .with_head_arc_v(head_arc_v)
        .holding_head(head_rigid);
    let body_rig = Arc::new(body_rig);
    Ok((models, textures, missing, Some(body_rig)))
}

/// A body as `wear` names it: its models (the body, then its head hung at
/// its `headhook` unless the head is `none`), their textures and those
/// missing, its fingers' hold (`HANDS`), its clips out of a fight and those
/// the engine plays on it.
pub(crate) struct Dressed {
    pub models: Vec<Placed>,
    pub textures: BTreeMap<String, TextureIr>,
    pub missing: Vec<String>,
    pub hold: Vec<(String, [f32; 4])>,
    pub gait: crate::gait::GaitClips,
    /// What the engine plays on a player (`acting::clips`).
    pub acted: Vec<(u16, Arc<asset_odyssey::anim::AnimationIr>)>,
    /// The solver of its robe skirts and capes (`loose_parts::worn`).
    pub(crate) loose: Option<Arc<crate::loose_parts::Model>>,
    pub head_arc_v: Option<f32>,
    /// How the clips of the body's chain may move the head's rigid nodes.
    pub head_rigid: viewer::HeadRigid,
}

/// `wear`'s body (in its texture) standing at `at`, dressed, in an area
/// whose `DefaultEnvMap` is `area_envmap`.
pub(crate) fn dress(
    resolver: &Resolver,
    (cache, made): (
        &mut BTreeMap<String, Option<ModelIr>>,
        &mut crate::loose_parts::Wearables,
    ),
    wear: &Wear,
    (at, area_envmap): ([f32; 3], Option<&str>),
) -> Result<Dressed, String> {
    let (body_name, head_name) = (wear.body.as_str(), wear.head.as_str());
    let mut body =
        viewer::cached(cache, resolver, body_name)?.ok_or(format!("{body_name}.mdl: not found"))?;
    viewer::retexture(&mut body, wear.texture.as_deref());
    let head = match head_name.eq_ignore_ascii_case("none") {
        true => None,
        false => {
            let mut head = viewer::cached(cache, resolver, head_name)?
                .ok_or(format!("{head_name}.mdl: not found"))?;
            viewer::retexture_head(&mut head, wear.head_texture.as_deref());
            let hook_node = body
                .node_index(hooks::HEAD_HOOK)
                .ok_or("headhook: not in the body")?;
            Some((head, hook_node, body.nodes[hook_node].world))
        }
    };
    let head_rigid = match &head {
        Some((head, _, _)) => viewer::head_rigid_in_chain(cache, resolver, &body, head)?,
        None => viewer::HeadRigid::default(),
    };
    let hands = viewer::clip(cache, resolver, &body, HANDS)?
        .ok_or(format!("{HANDS}: in no model of {body_name}'s chain"))?;
    let mut clips = [None, None, None];
    for (clip, name) in clips.iter_mut().zip(crate::gait::NAMES) {
        *clip = viewer::clip(cache, resolver, &body, name)?;
    }
    // What the engine plays on a player (`acting::clips`: a mine's disarm).
    let acted = viewer::scripted_clips(cache, resolver, false, &body)?;
    let loose = crate::loose_parts::worn((cache, made), resolver, (&body, Some(head_name)))?;
    let envmap = Some(viewer::WornEnvMap(wear.envmap.resolve(area_envmap)));
    let mut models = vec![Placed {
        envmap: envmap.clone(),
        ..Placed::at(body, at)
    }];
    let mut absent = None;
    if let Some((head, hook_node, hook)) = head {
        models.push(Placed {
            attach: Some(hook),
            hook: Some((0, hook_node)),
            envmap,
            ..Placed::at(head, [0.0; 3])
        });
        absent = viewer::hang_headgear(cache, resolver, &mut models, 1, wear.headgear.as_deref())?;
    }
    let (textures, mut missing) = viewer::textures(resolver, models.iter());
    missing.extend(absent.map(|name| format!("{name}.mdl")));
    Ok(Dressed {
        models,
        textures,
        missing,
        hold: finger_hold(&hands),
        gait: crate::gait::GaitClips {
            clips,
            strides: wear.strides,
        },
        acted,
        loose,
        head_arc_v: wear.head_arc_v,
        head_rigid,
    })
}

/// `weapons` hung in the hands of the body first in `models` (JA's hand
/// bolts for JA's own model): which of `models` each hand holds.
pub(crate) fn hang(
    models: &mut Vec<Placed>,
    weapons: &[Option<ModelIr>; 2],
    ja_hands: Option<&[Option<asset_ja::Bolt>; 2]>,
) -> [Option<usize>; 2] {
    let hands = weapons::hand_nodes(&models[0].ir, ja_hands);
    let mut held = [None, None];
    for (slot, ir) in weapons.iter().enumerate() {
        let (Some(ir), Some((node, local))) = (ir, hands[slot]) else {
            continue;
        };
        held[slot] = Some(models.len());
        models.push(Placed {
            hook: Some((0, node)),
            hook_local: Some(local),
            ..Placed::at(ir.clone(), [0.0; 3])
        });
    }
    held
}

/// Probes that animation clip caches and `play::dress` stay isolated across
/// K1 and TSL sessions in the same process, and that synthetic `ModelIr`
/// instances (`id == 0`) never pollute or hit cached entries
/// (`approved_tests::rig::return_to_menu`).
#[cfg(feature = "probes")]
pub fn cross_campaign_clip_probes() -> sim::probe::Checks {
    use asset_odyssey::anim::AnimationIr;

    let mut checks = Vec::new();

    // 1. Two synthetic models (`id == 0`) with the same name must never share
    //    `MODEL_CLIPS` entries.
    let synthetic = |length: f32| ModelIr {
        id: 0,
        name: "s_male02".into(),
        supermodel: None,
        nodes: Vec::new(),
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: vec![AnimationIr {
            name: "pause1".into(),
            length,
            transition: 0.25,
            root: None,
            tracks: Vec::new(),
            settings: Vec::new(),
            events: Vec::new(),
        }],
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    let first = synthetic(1.25);
    let second = synthetic(3.75);
    let got_first = viewer::clips_for(&first)
        .get("pause1")
        .map(|clip| clip.length);
    let got_second = viewer::clips_for(&second)
        .get("pause1")
        .map(|clip| clip.length);
    checks.push((
        "synthetic models with id 0 do not collide in MODEL_CLIPS",
        sim::probe::check(
            got_first == Some(1.25) && got_second == Some(3.75),
            format!("first={got_first:?}, second={got_second:?}"),
        ),
    ));

    // 2. Real K1 -> TSL -> K1 player dressing in one process.
    let discovery = crate::discover();
    let (Ok(k1), Ok(tsl)) = (
        viewer::resolver(&discovery, Game::Kotor1, None),
        viewer::resolver(&discovery, Game::Kotor2, None),
    ) else {
        checks.push((
            "cross-campaign dress isolation (K1 -> TSL -> K1)",
            Ok("skipped: both K1 and TSL installs are required".into()),
        ));
        return checks;
    };

    let make_wear = |body: &str, head: &str| Wear {
        body: body.into(),
        head: head.into(),
        head_texture: None,
        texture: None,
        headgear: None,
        strides: STRIDES,
        head_arc_v: None,
        envmap: asset_odyssey::creature::EnvMap::default(),
    };

    let k1_wear = make_wear("pmbal", "pmha01");
    let tsl_wear = make_wear("pmbam", "pmhc04");

    // Step A: Dress K1 player first, populating K1 supermodels in global caches.
    let mut k1_cache = BTreeMap::new();
    let mut k1_made = crate::loose_parts::Wearables::in_play();
    let k1_first = dress(
        &k1,
        (&mut k1_cache, &mut k1_made),
        &k1_wear,
        ([0.0; 3], None),
    );
    let k1_super = viewer::model(&k1, "s_male02").ok().flatten();
    let tsl_super = viewer::model(&tsl, "s_male02").ok().flatten();

    // Step B: Dress TSL Exile in the same process.
    let mut tsl_cache = BTreeMap::new();
    let mut tsl_made = crate::loose_parts::Wearables::in_play();
    let tsl_dressed = dress(
        &tsl,
        (&mut tsl_cache, &mut tsl_made),
        &tsl_wear,
        ([0.0; 3], None),
    );

    // Step C: Dress K1 player again after TSL.
    let mut k1_cache_after = BTreeMap::new();
    let mut k1_made_after = crate::loose_parts::Wearables::in_play();
    let k1_after = dress(
        &k1,
        (&mut k1_cache_after, &mut k1_made_after),
        &k1_wear,
        ([0.0; 3], None),
    );

    let clip_sig = |clip: &AnimationIr| {
        let track_count = clip.tracks.len();
        let total_orientations: usize = clip.tracks.iter().map(|t| t.orientations.len()).sum();
        let total_positions: usize = clip.tracks.iter().map(|t| t.positions.len()).sum();
        (
            clip.length.to_bits(),
            track_count,
            total_orientations,
            total_positions,
        )
    };

    let (Ok(k1_first), Ok(tsl_dressed), Ok(k1_after), Some(k1_super), Some(tsl_super)) =
        (k1_first, tsl_dressed, k1_after, k1_super, tsl_super)
    else {
        checks.push((
            "cross-campaign dress isolation (K1 -> TSL -> K1)",
            Err("failed to load K1 or TSL player models".into()),
        ));
        return checks;
    };

    checks.push((
        "K1 and TSL s_male02 receive distinct non-zero ModelIr ids",
        sim::probe::check(
            k1_super.id != 0 && tsl_super.id != 0 && k1_super.id != tsl_super.id,
            format!("k1_id={}, tsl_id={}", k1_super.id, tsl_super.id),
        ),
    ));

    let kolto_clips = ["cut010l", "cut011l", "cut012", "cut013l", "cut014"];
    let tsl_missing: Vec<&str> = kolto_clips
        .iter()
        .copied()
        .filter(|want| {
            !tsl_dressed
                .acted
                .iter()
                .any(|(_, clip)| clip.name.eq_ignore_ascii_case(want))
        })
        .collect();
    checks.push((
        "TSL Exile resolves Peragus kolto-tank cutscene clips after a K1 session",
        sim::probe::check(
            tsl_missing.is_empty(),
            format!("missing kolto clips: {tsl_missing:?}"),
        ),
    ));

    let expected_k1_pause = k1_super
        .animations
        .iter()
        .find(|clip| clip.name == "pause1")
        .map(clip_sig);
    let expected_tsl_pause = tsl_super
        .animations
        .iter()
        .find(|clip| clip.name == "pause1")
        .map(clip_sig);
    let got_tsl_pause = tsl_dressed.gait.clips[0].as_deref().map(clip_sig);
    let got_k1_first_pause = k1_first.gait.clips[0].as_deref().map(clip_sig);
    let got_k1_after_pause = k1_after.gait.clips[0].as_deref().map(clip_sig);

    checks.push((
        "TSL Exile pause1 comes from TSL s_male02 rather than cached K1 s_male02",
        sim::probe::check(
            expected_k1_pause != expected_tsl_pause
                && got_tsl_pause == expected_tsl_pause
                && got_k1_first_pause == expected_k1_pause
                && got_k1_after_pause == expected_k1_pause,
            format!(
                "expected_k1={expected_k1_pause:?}, expected_tsl={expected_tsl_pause:?}, got_tsl={got_tsl_pause:?}, got_k1_before={got_k1_first_pause:?}, got_k1_after={got_k1_after_pause:?}"
            ),
        ),
    ));

    let k1_has_cut010l = k1_after
        .acted
        .iter()
        .any(|(_, clip)| clip.name.eq_ignore_ascii_case("cut010l"));
    checks.push((
        "K1 player does not inherit TSL cutscene clips after a TSL session",
        sim::probe::check(
            !k1_has_cut010l,
            format!("k1_after has cut010l={k1_has_cut010l}"),
        ),
    ));

    checks
}
