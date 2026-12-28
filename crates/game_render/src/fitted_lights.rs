//! The lights of the games' own light fittings, placed by the game itself
//! (docs/LIGHTING-PLAN.md; a trial, `KJK_FITTED_LIGHTS=on` under Enhanced
//! lighting).
//!
//! A kind of fitting is a texture that glows. What each kind does is the
//! rule data of `data/lights/`: `k1.toml` and `tsl.toml` hold one entry for
//! each kind, and `fittings.toml` the lights placed by hand in one area.
//! `tools/light-kinds/kinds.py` says what an entry's fields mean.
//!
//! - **The lamps of a mesh** (`parts`). A mesh often holds several lamps.
//!   They are its pieces that do not touch, or the bright patches of its
//!   texture where the kind says so (`lamps = "bright"`).
//! - **A light on each lamp** (`lights`). It stands a little off the lamp,
//!   shines the way the lamp faces, and is a strip where the lamp is long.
//! - **The rooms' hidden lamps shine too.** A room's model holds lamps
//!   that light only characters today. Under the trial they light the
//!   rooms, each room's at one strength. That strength puts back the
//!   half of the room's baked light that the trial takes away, so a room with
//!   no fitting is about as bright as today. In a room with fittings the
//!   hidden lamps keep only `FILL_BESIDE` of that: the owner expects the
//!   glowing fittings to be what lights the room (17 November 2026).
//!
//! - **An area's light file.** The file `lights/<area>.toml` of a mod in
//!   the profile (`area_data`) changes the area's fitted lights
//!   and adds lights to them (`remaster_lights`), and states its rooms'
//!   levels for the bake (`remaster_levels`). Without the file nothing
//!   changes.
//!
//! The survey of `kjk light-kinds` finds the lamps with the same code, so
//! the pictures the owner approved and the game agree.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::asset::Assets;
use bevy::math::{Mat4, Vec2, Vec3};
use bevy::render::storage::ShaderBuffer;
use fmt_odyssey::dxt;

use kjk_game::scene::{placement, to_mat4};
use kjk_game::viewer::LoadedScene;

/// What `fittings.toml` places by hand (`fittings`).
pub(crate) struct Fittings {
    /// The `[[placed]]` lights, by their area's name in lower case.
    placed: BTreeMap<String, Vec<Light>>,
}

impl Fittings {
    fn read(text: &str) -> Fittings {
        let mut placed: BTreeMap<String, Vec<Light>> = BTreeMap::new();
        let doc = toml_edit::Document::parse(text).ok();
        let tables = (doc.as_ref())
            .and_then(|doc| doc.get("placed"))
            .and_then(toml_edit::Item::as_array_of_tables);
        for table in tables.into_iter().flatten() {
            let Some(area) = table.get("area").and_then(toml_edit::Item::as_str) else {
                continue;
            };
            let light = (|| {
                Some(Light {
                    at: three(table.get("at"))?,
                    colour: three(table.get("colour"))?,
                    radius: number(table.get("radius"))?,
                    way: three(table.get("way")).unwrap_or(Vec3::ZERO),
                    half: number(table.get("half")).unwrap_or(0.0),
                    aim: three(table.get("aim")).unwrap_or(Vec3::ZERO),
                    cone: number(table.get("cone")).unwrap_or(0.0),
                    air: number(table.get("air")).unwrap_or(1.0),
                    bright: false,
                })
            })();
            (placed.entry(area.to_ascii_lowercase()).or_default()).extend(light);
        }
        Fittings { placed }
    }
}

/// What the `fittings.toml` built into the program places by hand. The
/// file is parsed once in a run. Before, every area that loaded parsed the
/// file's 1,400 lines.
pub(crate) fn fittings() -> &'static Fittings {
    static FITTINGS_READ: OnceLock<Fittings> = OnceLock::new();
    FITTINGS_READ.get_or_init(|| Fittings::read(FITTINGS))
}

/// A light of a fitting, in game space.
#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    pub at: Vec3,
    pub colour: Vec3,
    pub radius: f32,
    /// The way a strip runs and half its length (metres); zeros for a
    /// light at one place.
    pub way: Vec3,
    pub half: f32,
    /// The way it shines and how narrow (`kjk_game::lights::GpuLight::aim`); zeros
    /// for a light that shines all ways.
    pub aim: Vec3,
    pub cone: f32,
    /// How much it lights the air (the volumetrics): 1 for a lamp, less for
    /// a light that a remaster light file places with no lamp to show it.
    pub air: f32,
    /// Whether its colour may pass `COLOUR_MOST` (`colour_range`): true for
    /// a light that a remaster light file places, false for the games' own
    /// fittings, which are held at `COLOUR_MOST` as they always were.
    pub bright: bool,
}

/// What a kind of fitting does (an entry of `data/lights/<game>.toml`).
#[derive(Clone)]
struct Kind {
    form: String,
    colour: Vec3,
    reach: f32,
    strength: f32,
    cone: f32,
    line: bool,
    gather: bool,
    off: Option<f32>,
    bright: bool,
    longest: Option<f32>,
    tint: bool,
    /// It shines where its mesh does not glow too.
    always: bool,
    /// A large lamp of it shines stronger than a small one (`GROW_WIDTH`).
    grow: bool,
    /// It shines although little of its texture is bright (a terminal's
    /// small displays).
    dark: bool,
    /// One light for each screen, aimed out of it and this far up from
    /// level (radians), as `LIFT_GATHER` says.
    lift: Option<f32>,
    /// A door of this texture takes this kind too. Other doors shed light
    /// only as force fields. Malachor's doors hold its red lamps, and the
    /// owner asked on 22 November 2026 that its red lights light it.
    door: bool,
}

/// A game's kinds by texture and whether it is on a placeable. `None` is a
/// kind that is no lamp.
type Kinds = BTreeMap<(String, bool), Option<Kind>>;

const TABLES: [&str; 2] = [
    include_str!("../../../data/lights/k1.toml"),
    include_str!("../../../data/lights/tsl.toml"),
];
use kjk_game::lamps::FITTINGS;
use kjk_game::light_mode::{Mode, classic, variable, wanted_in_mode, wanted_in_rt_mode};

/// How far off its surface a fitting's light stands (metres).
const OFF: f32 = 0.25;

/// A lamp lies on a piece when it is no farther from the piece's middle
/// than half the piece's length or width and this (metres). The piece then
/// takes the lamp's colour.
const ON_PIECE: f32 = 0.1;
/// A lamp longer than this from its middle shines as a strip, which ends
/// `STRIP_SHORT` metres before the lamp does.
const STRIP_FROM: f32 = 1.0;
const STRIP_SHORT: f32 = 0.3;
/// A fitting whose facing is shorter than this (its square) faces no one
/// way, so its light has no cone.
const FACES: f32 = 0.25;
/// The tiny pieces of a gathered kind within this of each other (metres)
/// share one light, which stands `GATHER_UP` metres above their middle.
const GATHER: f32 = 3.0;
const GATHER_UP: f32 = 0.6;

/// The pieces of a kind with a `lift` within this of each other (metres)
/// are one screen and share one light. It stands `OFF` out of their middle
/// and shines the way they face, turned up by the lift. A terminal had a
/// light on every glowing piece, about eleven, and with no cone they lit
/// every side alike. The owner, walking KOTOR 1 on 21 November 2026: a
/// terminal's light should come out of its monitor, diagonally up.
const LIFT_GATHER: f32 = 1.0;
/// A mesh larger than this is a sky or a backdrop (square metres).
const SKY_M2: f32 = 2000.0;
/// A texel brighter than this counts as bright, and a texture with at
/// least `BRIGHT_SHARE` of its texels bright looks like a light
/// (`kjk room-lights`).
const BRIGHT: f32 = 0.75;
const BRIGHT_SHARE: f32 = 0.1;
/// The longest side at which a texture's brightness is read (texels).
const BRIGHTNESS_SIDE: usize = 64;
/// A hidden lamp of one strong colour (its strongest channel more than
/// twice the next) counts at this much, or its room turns that colour.
const STRONG_COLOUR: f32 = 0.35;
/// How much of the baked light taken away the hidden lamps put back. It
/// was fitted on the Harbinger (2.8) and the Dantooine enclave (3.1).
const FILL_GAIN: f32 = 3.0;
/// The least and the most an area's hidden lamps are strengthened.
const FILL_RANGE: (f32, f32) = (0.05, 2.0);
/// How much of their strength the hidden lamps keep in a room that has
/// light fittings.
const FILL_BESIDE: f32 = 0.3;
/// How bright the lights may make a room (`level`), as a stored level of
/// light where 1 is full white. Over all its baked surfaces the room may
/// show `LEVEL_OVER` times what it shows today, or `LEVEL_LIFT` where that
/// is more: a dark room may be lifted, and a bright one stays as bright as
/// it is. The brightest twentieth of its surfaces may show `LEVEL_HOT`, and
/// the brightest hundredth `LEVEL_PEAK` times that. On the Harbinger, which
/// the owner walked and approved, the rooms show up to 0.55, 1.06 and
/// 1.35, so nothing changes there.
const LEVEL_OVER: f32 = 1.1;
const LEVEL_LIFT: f32 = 0.56;
const LEVEL_HOT: f32 = 1.1;
const LEVEL_PEAK: f32 = 1.24;
/// A room that is bright today may show less on its brightest surfaces:
/// `LEVEL_HOT_BRIGHT` where it shows `LEVEL_BRIGHT.1` today, and
/// `LEVEL_HOT` where it shows `LEVEL_BRIGHT.0` or less, which every room
/// of the Harbinger does. The Endar Spire's rooms show 0.26 to 0.55 today,
/// and their walls are near white beside a lamp already. With `LEVEL_HOT`
/// a wall beside a row of lamps showed twice what it shows today, and the
/// owner said of it: "this side is too bright, the opposite wall is not as
/// bright". The two numbers are this branch's judgement from pictures of
/// six places there. The owner has not seen them.
const LEVEL_HOT_BRIGHT: f32 = 0.7;
const LEVEL_BRIGHT: (f32, f32) = (0.38, 0.54);
/// A light no stronger than this is faint (a screen, a sign, a room's
/// hidden lamp). `level` leaves it as it is where the faint lights alone
/// keep the room's brightest surfaces under `LEVEL_FAINT_PART` of what
/// they may show, so that every fitting still sheds a little light in a
/// room whose lamps are made much weaker. Where they do not (a bridge
/// full of screens), they are made weaker by one share too, and the lamps
/// have the rest.
const LEVEL_FAINT: f32 = 0.65;
const LEVEL_FAINT_PART: f32 = 0.8;
/// A piece of a room's surface is at most this large where the level is
/// measured (square metres), and the brightest pieces are these shares of
/// the surfaces.
const LEVEL_PIECE: f32 = 0.5;
const LEVEL_HOT_SHARE: f32 = 0.05;
const LEVEL_PEAK_SHARE: f32 = 0.01;
/// A length cut from a long lamp that bends (`lengths`) shines at this
/// much of its kind's strength. The lengths lie end to end and each
/// lights the wall beside its neighbours too, so together at full strength
/// they would light the hall more than one long lamp does.
const CUT_SHARE: f32 = 0.6;
/// A lamp of a kind that grows (`grow`) shines at its kind's strength
/// when its size is no more than this, as a tube or two are. Its size is
/// the square root of its glowing area (metres). A larger one, a panel of
/// several tubes, shines stronger by its size, up to `GROW_MOST` times.
const GROW_WIDTH: f32 = 0.7;
const GROW_MOST: f32 = 1.5;
/// How far under a hidden lamp its light is measured (metres).
const FILL_UNDER: f32 = 1.5;

/// A lamp of a room that the files do not set to glow is switched on by
/// the stored lightmap on it. The games light such a lamp with the lightmap
/// alone, so it looks lit and sheds no light. It shines from `ON_FROM` of
/// full white on its brighter surfaces, and at its kind's whole strength
/// from `ON_FULL`. The owner walked Peragus on 18 November 2026 and said of
/// such lamps: "these light panels only emit light at the top of them" and
/// "its actual panels dont emit any light at all, we should make them glow".
const ON_FROM: f32 = 0.3;
const ON_FULL: f32 = 0.6;
/// The share of a lamp's surfaces that are darker than the level it is
/// judged by. Its housing lies in shadow, and its tubes do not.
const ON_ABOVE: f32 = 0.75;
/// A switched lamp shines at this share of its kind's strength at the most,
/// and its brightest texels glow this much over their baked light. At its
/// kind's whole strength and a full glow its frame showed as white as its
/// tubes, and the owner said: "it just looks too bright and the frame of the
/// lamp is equally bright like the panel". It was 0.6 until the Harbinger's
/// ceiling lamps filled in the shadow under a terminal, and the owner said
/// on 18 November 2026: "I'm missing the shadow from the terminal". At a
/// quarter the shadow shows as it did before these lamps shone.
const SWITCHED_SHARE: f32 = 0.25;
pub const SWITCHED_GLOW: f32 = 0.35;
/// A glowing texture that the rule data does not name is a screen or a
/// panel. Each bright patch of it sheds a faint light of the patch's own
/// colour, this strong and this far (metres), in a cone this narrow. The
/// owner said of Peragus's consoles and displays: "this can emit some light
/// from its panels" and "give em a lil light from the panels".
const UNNAMED_STRENGTH: f32 = 0.5;
const UNNAMED_REACH: f32 = 3.0;
const UNNAMED_CONE: f32 = 0.2;
/// An unnamed glowing piece wider than this is a wall or a backdrop, and
/// sheds nothing (metres, the square root of its area).
const UNNAMED_WIDEST: f32 = 8.0;
/// An unnamed glowing piece no wider than this sheds light although no
/// texel of it is bright: a beacon or a crystal (metres).
const UNNAMED_SMALL: f32 = 1.0;
/// A door's glowing mesh sheds light only where its bright texels are this
/// strongly coloured (the strongest channel less the weakest): a force
/// field. A door of grey metal glows in the files in place of baked light.
const FIELD_CHROMA: f32 = 0.5;

/// What a glowing texture that the rule data does not name does.
fn unnamed() -> Kind {
    Kind {
        form: "faint".to_string(),
        colour: Vec3::ONE,
        reach: UNNAMED_REACH,
        strength: UNNAMED_STRENGTH,
        cone: UNNAMED_CONE,
        line: false,
        gather: false,
        off: None,
        bright: true,
        longest: None,
        tint: true,
        always: false,
        grow: false,
        dark: true,
        lift: None,
        door: false,
    }
}

/// How much of its kind's strength a room's lamp that the files do not set
/// to glow shines at, from 0 to 1 (`ON_FROM`). `stored` is the lightmap the
/// game's data stores for the mesh. `wanted` says whether the area's
/// fitted lights shine (`wanted_in`). Without them, and for a mesh that
/// glows, a mesh of no lamp or a faint kind's mesh, it gives 0.
pub fn switched_on(
    mesh: &asset_odyssey::model::MeshIr,
    wanted: bool,
    stored: impl FnOnce() -> Option<TextureIr>,
) -> f32 {
    switched_on_with(mesh, wanted, kinds(), stored)
}

fn switched_on_with(
    mesh: &asset_odyssey::model::MeshIr,
    wanted: bool,
    all_kinds: &[Kinds; 2],
    stored: impl FnOnce() -> Option<TextureIr>,
) -> f32 {
    if !wanted || mesh.skin.is_some() || mesh.self_illum.iter().any(|&v| v > 0.0) {
        return 0.0;
    }
    let Some(texture) = mesh.texture.as_deref() else {
        return 0.0;
    };
    let key = (texture.to_ascii_lowercase(), false);
    let lamp = (all_kinds.iter())
        .any(|game| matches!(game.get(&key), Some(Some(kind)) if kind.form != "faint"));
    if !lamp || mesh.uv2.len() != mesh.positions.len() {
        return 0.0;
    }
    let Some((width, height, map)) = stored().and_then(|stored| texels(&stored, 128)) else {
        return 0.0;
    };
    let map = LampTexture::new(width, height, map);
    // Each triangle's size and the stored light at its middle.
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        let corner = |i: u32| {
            let at = Vec3::from_array(*mesh.positions.get(i as usize)?);
            Some((at, Vec2::from_array(mesh.uv2[i as usize])))
        };
        let (Some(a), Some(b), Some(c)) = (corner(a), corner(b), corner(c)) else {
            continue;
        };
        let size = 0.5 * (b.0 - a.0).cross(c.0 - a.0).length();
        if size > 1e-8 {
            let level = brightness(&map.at(((a.1 + b.1 + c.1) / 3.0).to_array()));
            pieces.push((size, level));
        }
    }
    let area: f32 = pieces.iter().map(|piece| piece.0).sum();
    if area <= 0.0 {
        return 0.0;
    }
    pieces.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (mut under, mut level) = (0.0, 0.0);
    for (size, at) in &pieces {
        under += size;
        level = *at;
        if under >= ON_ABOVE * area {
            break;
        }
    }
    let t = ((level - ON_FROM) / (ON_FULL - ON_FROM)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Each game's kinds, read once from the tables built into the program.
fn kinds() -> &'static [Kinds; 2] {
    static KINDS: OnceLock<[Kinds; 2]> = OnceLock::new();
    KINDS.get_or_init(|| TABLES.map(|text| read_kinds(text).unwrap_or(Kinds::new())))
}

/// Built-in kinds with `level_data`'s `lighting/kinds.toml` overrides layered
/// on top without mutating global state.
enum KindsRef {
    BuiltIn(&'static [Kinds; 2]),
    Merged([Kinds; 2]),
}

impl std::ops::Deref for KindsRef {
    type Target = [Kinds; 2];

    fn deref(&self) -> &[Kinds; 2] {
        match self {
            KindsRef::BuiltIn(k) => k,
            KindsRef::Merged(k) => k,
        }
    }
}

fn kind_from_shine(shine: &level_data::kinds::Shine) -> Kind {
    Kind {
        form: shine.form.clone(),
        colour: Vec3::from_array(shine.colour),
        reach: shine.reach,
        strength: shine.strength,
        cone: shine.cone,
        line: shine.line,
        gather: shine.gather,
        off: shine.off,
        bright: shine.bright,
        longest: shine.longest,
        tint: shine.tint,
        always: shine.always,
        grow: shine.grow,
        dark: shine.dark,
        lift: shine.lift,
        door: shine.door,
    }
}

fn kinds_for(game: Option<vfs::Game>, level_data: &kjk_game::level_data::LevelData) -> KindsRef {
    if level_data.kinds.is_empty() {
        return KindsRef::BuiltIn(kinds());
    }
    let mut merged = kinds().clone();
    let targets: &[usize] = match game {
        Some(vfs::Game::Kotor1) => &[0],
        Some(vfs::Game::Kotor2) => &[1],
        _ => &[0, 1],
    };
    for light_kind in &level_data.kinds {
        let key = (
            light_kind.texture.to_ascii_lowercase(),
            light_kind.on == level_data::area::Fixture::Placeable,
        );
        let value = light_kind.shine.as_ref().map(kind_from_shine);
        for &idx in targets {
            merged[idx].insert(key.clone(), value.clone());
        }
    }
    KindsRef::Merged(merged)
}

fn number(item: Option<&toml_edit::Item>) -> Option<f32> {
    let item = item?;
    (item.as_float().map(|v| v as f32)).or_else(|| item.as_integer().map(|v| v as f32))
}

fn three(item: Option<&toml_edit::Item>) -> Option<Vec3> {
    let array = item?.as_array()?;
    let at = |index: usize| {
        let value = array.get(index)?;
        (value.as_float().map(|v| v as f32)).or_else(|| value.as_integer().map(|v| v as f32))
    };
    Some(Vec3::new(at(0)?, at(1)?, at(2)?))
}

fn read_kinds(text: &str) -> Option<Kinds> {
    let doc = toml_edit::Document::parse(text).ok()?;
    let mut kinds = Kinds::new();
    for table in doc.get("kind")?.as_array_of_tables()?.iter() {
        let text = |key: &str| table.get(key).and_then(toml_edit::Item::as_str);
        let flag = |key: &str| (table.get(key).and_then(toml_edit::Item::as_bool)).unwrap_or(false);
        let Some(texture) = text("texture") else {
            continue;
        };
        let key = (
            texture.to_ascii_lowercase(),
            text("on") == Some("placeable"),
        );
        let lamp = (table.get("lamp").and_then(toml_edit::Item::as_bool)).unwrap_or(true);
        let kind = lamp
            .then(|| {
                Some(Kind {
                    form: text("form")?.to_string(),
                    colour: three(table.get("colour"))?,
                    reach: number(table.get("reach"))?,
                    strength: number(table.get("strength"))?,
                    cone: number(table.get("cone")).unwrap_or(0.0),
                    line: flag("line"),
                    gather: flag("gather"),
                    off: number(table.get("off")),
                    bright: text("lamps") == Some("bright"),
                    longest: number(table.get("longest")),
                    tint: flag("tint"),
                    always: flag("always"),
                    grow: flag("grow"),
                    dark: flag("dark"),
                    lift: number(table.get("lift")),
                    door: flag("door"),
                })
            })
            .flatten();
        kinds.insert(key, kind);
    }
    Some(kinds)
}

/// The module a scene's name names. Play's scene is named for the
/// player's body and the module (`play pmbal in danm13`, `play::compose`);
/// a module's own scene is named for the module alone.
fn module_of(scene: &str) -> &str {
    scene.rsplit(" in ").next().unwrap_or(scene)
}

/// The lights placed by hand in `module` under decision D23:
/// - Under Classic lighting (`classic == true`), both built-in and mod lights
///   stay off.
/// - Under Enhanced lighting, a mod's `[[light]]` entries add to the built-in
///   `[[placed]]` entries of `fittings.toml`, unless the mod sets
///   `own_lights = true`, which turns off the built-in lights first.
pub fn placed_for_area(
    module: &str,
    level_data: &kjk_game::level_data::LevelData,
    classic: bool,
) -> Vec<Light> {
    if classic {
        return Vec::new();
    }
    let area = level_data.area(module);
    let own_lights = area.and_then(|a| a.own_lights).unwrap_or(false);
    let mut out = if own_lights {
        Vec::new()
    } else {
        (fittings().placed.get(&module.to_ascii_lowercase())).map_or_else(Vec::new, Vec::clone)
    };
    if let Some(area) = area {
        out.extend(area.lights.iter().map(|light| Light {
            at: Vec3::from_array(light.at),
            colour: Vec3::from_array(light.colour),
            radius: light.radius,
            way: Vec3::from_array(light.way),
            half: light.half,
            aim: Vec3::from_array(light.aim),
            cone: light.cone,
            air: 1.0,
            bright: false,
        }));
    }
    out
}

/// The area a scene shows: its ARE's resref. A play scene's name is
/// "play <who> in <module>", and a K1 module's name is not its area's, so
/// the area's light file is found by the resref.
fn area_of(loaded: &LoadedScene) -> String {
    if loaded.weather.resref.is_empty() {
        kjk_game::pipelines::module_of(&loaded.name)
    } else {
        loaded.weather.resref.to_ascii_lowercase()
    }
}

/// The `[[placed]]` lights of an area's light file `text`, each with the
/// texture it stands in for (`instead_of`), if any. An entry that names an
/// area other than `area` is left out.
fn placed_in(text: &str, area: &str) -> Vec<(Light, Option<String>)> {
    let Ok(doc) = toml_edit::Document::parse(text) else {
        return Vec::new();
    };
    let Some(tables) = (doc.get("placed")).and_then(toml_edit::Item::as_array_of_tables) else {
        return Vec::new();
    };
    (tables.iter())
        .filter(|table| {
            (table.get("area").and_then(toml_edit::Item::as_str))
                .is_none_or(|name| name.eq_ignore_ascii_case(area))
        })
        .filter_map(|table| {
            let light = Light {
                at: three(table.get("at"))?,
                colour: three(table.get("colour"))?,
                radius: number(table.get("radius"))?,
                way: three(table.get("way")).unwrap_or(Vec3::ZERO),
                half: number(table.get("half")).unwrap_or(0.0),
                aim: three(table.get("aim")).unwrap_or(Vec3::ZERO),
                cone: number(table.get("cone")).unwrap_or(0.0),
                air: number(table.get("air")).unwrap_or(1.0),
                bright: true,
            };
            let instead =
                (table.get("instead_of").and_then(toml_edit::Item::as_str)).map(str::to_string);
            Some((light, instead))
        })
        .collect()
}

/// How the area's light file changes its fitted lights, after `level`. A
/// `[[change]]` finds the lights of one texture (`texture`, the name
/// `KJK_FITTED_DUMP` gives as what a light is from) whose place lies within
/// `within` metres of `near`. It sets their `reach` (metres), their
/// `colour`, the way they shine (`aim`), how narrow (`cone`) and how much
/// they light the air (`air`), and multiplies their colour by `strength`. A
/// light is found by its place and not by its number in the list, so a
/// change still finds its light when other lights join the list. Its
/// `[[placed]]` lights are added after `level`, so they do not dim the
/// room's other lamps. A placed light with `instead_of` stands in for a
/// lamp of that texture that the game gives no light today. It is left out
/// once a light of that texture lies within `CHANGE_WITHIN` of it, so it
/// gives way to the lamp's own light when the game finds the lamp. The
/// placed lights are added before the changes run, and a stand-in goes by
/// its lamp's texture, so a change reaches the stand-in today and the
/// lamp's own light later. A placed light without `instead_of` goes by
/// `remaster`.
#[doc(hidden)]
pub fn remaster_lights(area: &str, text: &str, lights: &mut Vec<Light>, sources: &mut Vec<String>) {
    let Ok(doc) = toml_edit::Document::parse(text) else {
        bevy::log::warn!("light file lights/{area}.toml is not TOML, so its lights are left out");
        return;
    };
    let placed = placed_in(text, area);
    let wanted = placed.len();
    let added: Vec<(Light, String)> = (placed.into_iter())
        .filter(|(light, instead)| {
            instead.as_deref().is_none_or(|texture| {
                !(lights.iter().zip(sources.iter())).any(|(other, source)| {
                    source.eq_ignore_ascii_case(texture)
                        && other.at.distance(light.at) <= CHANGE_WITHIN
                })
            })
        })
        .map(|(light, instead)| (light, instead.unwrap_or_else(|| "remaster".to_string())))
        .collect();
    bevy::log::info!(
        "light file lights/{area}.toml adds {} lights, and {} stand-ins give way to the game's own",
        added.len(),
        wanted - added.len()
    );
    for (light, source) in added {
        lights.push(light);
        sources.push(source);
    }
    let changes = (doc.get("change")).and_then(toml_edit::Item::as_array_of_tables);
    for (entry, table) in changes
        .into_iter()
        .flat_map(|tables| tables.iter())
        .enumerate()
    {
        let (Some(texture), Some(near)) = (
            table.get("texture").and_then(toml_edit::Item::as_str),
            three(table.get("near")),
        ) else {
            bevy::log::warn!(
                "light file lights/{area}.toml: change {entry} needs a texture and near"
            );
            continue;
        };
        let within = number(table.get("within")).unwrap_or(CHANGE_WITHIN);
        let mut found = 0;
        for (light, source) in lights.iter_mut().zip(sources.iter()) {
            if !source.eq_ignore_ascii_case(texture) || light.at.distance(near) > within {
                continue;
            }
            found += 1;
            if let Some(colour) = three(table.get("colour")) {
                light.colour = colour;
            }
            if let Some(strength) = number(table.get("strength")) {
                light.colour *= strength;
            }
            if let Some(reach) = number(table.get("reach")) {
                light.radius = reach;
            }
            if let Some(aim) = three(table.get("aim")) {
                light.aim = aim.normalize_or_zero();
            }
            if let Some(cone) = number(table.get("cone")) {
                light.cone = cone;
            }
            if let Some(air) = number(table.get("air")) {
                light.air = air;
            }
        }
        if found == 0 {
            bevy::log::warn!(
                "light file lights/{area}.toml: change {entry} finds no {texture} light within {within} m of {near}"
            );
        }
    }
}

/// How far from a change's `near` its lights may lie (metres).
const CHANGE_WITHIN: f32 = 0.5;

/// The rooms' levels that the area's light file states for the bake
/// (`[[level]]`: a room and its level), as a levels file of
/// `data/lights/levels/` holds them. `detail-bake` aims set `b` at them
/// before any level its `--levels` file gives.
pub fn remaster_levels(area_data: &kjk_game::area_data::AreaData) -> Vec<(String, f32)> {
    let Some(text) = area_data.light_file() else {
        return Vec::new();
    };
    let Ok(doc) = toml_edit::Document::parse(text) else {
        return Vec::new();
    };
    let levels = (doc.get("level")).and_then(toml_edit::Item::as_array_of_tables);
    (levels.into_iter().flat_map(|tables| tables.iter()))
        .filter_map(|table| {
            let room = table.get("room").and_then(toml_edit::Item::as_str)?;
            Some((room.to_ascii_lowercase(), number(table.get("level"))?))
        })
        .collect()
}

/// A texture's colours (0 to 1, as stored) at its first level no wider or
/// taller than `side`, row by row, with its width and height. Oversized
/// textures that lack smaller mip levels (such as unmipped modded TGAs) are
/// stride-sampled down to at most `side` texels on their longest edge.
fn texels(texture: &TextureIr, side: usize) -> Option<(usize, usize, Vec<[f32; 3]>)> {
    if texture.width == 0 || texture.height == 0 || side == 0 {
        return None;
    }
    let size = |level: usize| {
        (
            (texture.width as usize >> level).max(1),
            (texture.height as usize >> level).max(1),
        )
    };
    let level = (0..texture.mips.len())
        .find(|&level| size(level).0.max(size(level).1) <= side)
        .or(texture.mips.len().checked_sub(1))?;
    let (width, height) = size(level);
    let data = &texture.mips[level];
    // Stock KOTOR textures without full mip chains (up to 512x512) stay
    // bit-exact; only oversized unmipped textures (such as modded 1K–4K HD
    // TGAs) are stride-sampled down to `side`.
    let step = if width.max(height) > side.max(512) {
        width.max(height).div_ceil(side).max(1)
    } else {
        1
    };
    let decoded_buf: Vec<u8>;
    let rgba: &[u8] = match texture.encoding {
        Encoding::Rgba8 => {
            if data.len() < width.checked_mul(height)?.checked_mul(4)? {
                return None;
            }
            data.as_slice()
        }
        Encoding::Rgba16Float => {
            decoded_buf = asset_odyssey::lightmap::decode_rgba16f(data, width, height)?;
            decoded_buf.as_slice()
        }
        Encoding::Bc1 | Encoding::Bc1Holes => {
            decoded_buf = dxt::decode(data, width, height, false)?;
            decoded_buf.as_slice()
        }
        Encoding::Bc3 => {
            decoded_buf = dxt::decode(data, width, height, true)?;
            decoded_buf.as_slice()
        }
    };
    if step == 1 {
        let texels: Vec<[f32; 3]> = (rgba.as_chunks::<4>().0.iter())
            .take(width * height)
            .map(|[r, g, b, _]| [*r, *g, *b].map(|v| f32::from(v) / 255.0))
            .collect();
        return (texels.len() == width * height).then_some((width, height, texels));
    }
    let out_w = width.div_ceil(step);
    let out_h = height.div_ceil(step);
    let mut texels = Vec::with_capacity(out_w * out_h);
    for oy in 0..out_h {
        let sy = (oy * step).min(height - 1);
        let row = sy * width;
        for ox in 0..out_w {
            let sx = (ox * step).min(width - 1);
            let off = (row + sx) * 4;
            let px = rgba.get(off..off + 3)?;
            texels.push([
                f32::from(px[0]) / 255.0,
                f32::from(px[1]) / 255.0,
                f32::from(px[2]) / 255.0,
            ]);
        }
    }
    (texels.len() == out_w * out_h).then_some((out_w, out_h, texels))
}

fn brightness(texel: &[f32; 3]) -> f32 {
    0.2126 * texel[0] + 0.7152 * texel[1] + 0.0722 * texel[2]
}

/// A texel's strongest channel. A red or an orange lamp is bright by it
/// and dim by `brightness`.
fn strongest(texel: &[f32; 3]) -> f32 {
    texel[0].max(texel[1]).max(texel[2])
}

/// The lights of one kind's fittings. A fitting is as `parts` gives a
/// lamp.
fn lights_of(kind: &Kind, fittings: &[[f32; 14]], cut: &[bool], out: &mut Vec<Light>) {
    let colour = kind.colour * kind.strength;
    if let Some(lift) = kind.lift {
        let mut screens: Vec<(Vec3, Vec<Vec3>, Vec3)> = Vec::new();
        for fitting in fittings {
            let at = Vec3::new(fitting[0], fitting[1], fitting[2]);
            let facing = Vec3::new(fitting[3], fitting[4], fitting[5]);
            match (screens.iter_mut()).find(|screen| screen.0.distance(at) < LIFT_GATHER) {
                Some(screen) => {
                    screen.1.push(at);
                    screen.2 += facing;
                }
                None => screens.push((at, vec![at], facing)),
            }
        }
        let off = kind.off.unwrap_or(OFF);
        out.extend(screens.iter().map(|(_, places, facing)| {
            let level = Vec3::new(facing.x, facing.y, 0.0).normalize_or_zero();
            let aim = if level == Vec3::ZERO {
                Vec3::ZERO
            } else {
                level * lift.cos() + Vec3::Z * lift.sin()
            };
            // A screen's light is as strong as its pieces' lights were
            // together, so the kind's strength still says how much light
            // a terminal gives.
            Light {
                at: places.iter().sum::<Vec3>() / places.len() as f32 + aim * off,
                colour: colour * places.len() as f32,
                radius: kind.reach,
                way: Vec3::ZERO,
                half: 0.0,
                aim,
                cone: if aim == Vec3::ZERO { 0.0 } else { kind.cone },
                air: 1.0,
                bright: false,
            }
        }));
        return;
    }
    if kind.gather {
        let mut groups: Vec<Vec<Vec3>> = Vec::new();
        for fitting in fittings {
            let at = Vec3::new(fitting[0], fitting[1], fitting[2]);
            match (groups.iter_mut()).find(|group| group[0].distance(at) < GATHER) {
                Some(group) => group.push(at),
                None => groups.push(vec![at]),
            }
        }
        out.extend(groups.iter().map(|group| Light {
            at: group.iter().sum::<Vec3>() / group.len() as f32 + Vec3::Z * GATHER_UP,
            colour,
            radius: kind.reach,
            way: Vec3::ZERO,
            half: 0.0,
            aim: Vec3::ZERO,
            cone: 0.0,
            air: 1.0,
            bright: false,
        }));
        return;
    }
    let off = kind.off.unwrap_or(OFF);
    for (fitting, cut) in fittings.iter().zip(cut) {
        let [x, y, z, fx, fy, fz, _, lx, ly, lz, half, red, green, blue] = *fitting;
        let (facing, own) = (Vec3::new(fx, fy, fz), Vec3::new(red, green, blue));
        let faces = kind.cone > 0.0 && facing.length_squared() > FACES;
        let (way, half) = if kind.line {
            (Vec3::new(lx, ly, lz), half)
        } else if half > STRIP_FROM && kind.form != "down" {
            (Vec3::new(lx, ly, lz), half - STRIP_SHORT)
        } else {
            (Vec3::ZERO, 0.0)
        };
        let grown = if kind.grow {
            (fitting[6] / GROW_WIDTH).clamp(1.0, GROW_MOST)
        } else {
            1.0
        } * if *cut { CUT_SHARE } else { 1.0 };
        out.push(Light {
            at: Vec3::new(x, y, z) + facing * off,
            colour: grown
                * if kind.tint && own.max_element() > 0.0 {
                    own * kind.strength
                } else {
                    colour
                },
            radius: kind.reach,
            way,
            half,
            aim: if faces { facing } else { Vec3::ZERO },
            cone: if faces { kind.cone } else { 0.0 },
            air: 1.0,
            bright: false,
        });
    }
}

/// How much of a fight's light is left at a distance (`odyssey_fight_lights.wesl`,
/// `fight_falloff`).
pub(crate) fn falloff(distance: f32, radius: f32) -> f32 {
    if distance >= radius {
        return 0.0;
    }
    let edge = (1.0 - (distance / radius).powi(4)).max(0.0);
    edge * edge / (1.0 + (distance / (0.45 * radius)).powi(2))
}

/// The fitted lights of a scene: a light on each lamp of each kind the
/// rule data knows, the lights placed by hand in its area, and the rooms'
/// hidden lamps (the module doc).
pub fn lights(loaded: &LoadedScene) -> Vec<Light> {
    explained(loaded)
        .into_iter()
        .map(|(light, _, _)| light)
        .collect()
}

/// `lights`, each with where it comes from: its kind's texture for a
/// fitting's light, `placed` for one placed by hand, `hidden lamp` for a
/// room's hidden lamp; and whether its fitting is on a placeable (the
/// kind's `on`).
pub fn explained(loaded: &LoadedScene) -> Vec<(Light, String, bool)> {
    explain(
        loaded,
        std::env::var("KJK_FITTED_DUMP").ok().as_deref(),
        false,
    )
}

/// Writes `loaded`'s lights to `path` as `KJK_FITTED_DUMP` would have the
/// game write them, for `kjk detail-bake --lights`, lit as under the live
/// trial (`Mode::Live`) without mutating any global mode state (finding 85).
pub fn dump_lights(loaded: &LoadedScene, path: &str) {
    explain(loaded, Some(path), true);
}

fn explain(
    loaded: &LoadedScene,
    dump_to: Option<&str>,
    force_live: bool,
) -> Vec<(Light, String, bool)> {
    let doors: BTreeSet<usize> = loaded.doors.iter().map(|door| door.model).collect();
    // The doors are among them. A door sheds light only as a force field
    // (`FIELD_CHROMA`).
    // A lamp placed by hand counts as a placeable's model or a room's by its
    // kind (`lamps`); it is never a room of the layout.
    let lamps: BTreeMap<usize, bool> = (loaded.lamps.iter())
        .filter_map(|&(model, on)| Some((model?, on)))
        .collect();
    let placeables: BTreeSet<usize> = (loaded.instance_models.values().copied())
        .chain(doors.iter().copied())
        .chain(lamps.iter().filter(|(_, on)| **on).map(|(model, _)| *model))
        .collect();
    let room_of = |model: usize| (loaded.rooms.iter()).position(|room| room.model == Some(model));
    // The glowing meshes of rooms and placeables: the model, the mesh,
    // and whether it is on a placeable.
    let all = kinds_for(loaded.game, &loaded.level_data);
    let [k1, tsl] = &*all;
    // A kind that shines where its mesh does not glow (`always`).
    let always = |texture: &str, on: bool| {
        let key = (texture.to_ascii_lowercase(), on);
        [k1, tsl]
            .iter()
            .any(|game| matches!(game.get(&key), Some(Some(kind)) if kind.always))
    };
    let switched_wanted = force_live || wanted_in_rt_mode(loaded.lighting_mode, loaded.baked);
    // How much each lamp of a room that does not glow in the files shines
    // (`switched_on`), by its model and mesh.
    let mut switched: BTreeMap<(usize, usize), f32> = BTreeMap::new();
    for (model, placed) in loaded.models.iter().enumerate() {
        if rules::task_budget::is_cancelled() {
            return Vec::new();
        }
        if room_of(model).is_none() {
            continue;
        }
        for (index, mesh) in placed.ir.meshes.iter().enumerate() {
            let share = switched_on_with(mesh, switched_wanted, &all, || {
                loaded.stored_lightmap(mesh.lightmap.as_ref()?).cloned()
            });
            if share > 0.0 {
                switched.insert((model, index), share);
            }
        }
    }
    let glowing: Vec<(usize, usize, bool)> = (loaded.models.iter().enumerate())
        .filter(|(model, _)| {
            room_of(*model).is_some() || placeables.contains(model) || lamps.contains_key(model)
        })
        .flat_map(|(model, placed)| {
            let on = placeables.contains(&model);
            let switched = &switched;
            (placed.ir.meshes.iter().enumerate())
                .filter(move |(index, mesh)| {
                    mesh.skin.is_none()
                        && mesh.texture.as_deref().is_some_and(|texture| {
                            mesh.self_illum.iter().any(|&v| v > 0.0)
                                || always(texture, on)
                                || switched.contains_key(&(model, *index))
                        })
                })
                .map(move |(mesh, _)| (model, mesh, on))
        })
        .collect();
    let name = |model: usize, mesh: usize| {
        (loaded.models[model].ir.meshes[mesh].texture.as_deref())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let known = |game: &Kinds| {
        (glowing.iter())
            .filter(|(model, mesh, on)| game.contains_key(&(name(*model, *mesh), *on)))
            .count()
    };
    let game = match loaded.game {
        Some(vfs::Game::Kotor1) => k1,
        Some(vfs::Game::Kotor2) => tsl,
        _ => {
            if known(tsl) > known(k1) {
                tsl
            } else {
                k1
            }
        }
    };

    // Pre-decode each unique glowing texture once so worker threads only
    // read shared `LampTexture`s.
    let mut lamp_textures: HashMap<String, Option<(LampTexture, f32)>> = HashMap::new();
    for &(model, mesh_index, _) in &glowing {
        if rules::task_budget::is_cancelled() {
            return Vec::new();
        }
        let texture = name(model, mesh_index);
        lamp_textures.entry(texture).or_insert_with(|| {
            let mesh = &loaded.models[model].ir.meshes[mesh_index];
            let ir = loaded.textures.get(mesh.texture.as_ref()?)?;
            let (width, height, colours) = texels(ir, LAMP_TEXTURE)?;
            let (_, _, small) = texels(ir, BRIGHTNESS_SIDE)?;
            let bright = small.iter().filter(|texel| strongest(texel) > BRIGHT);
            let share = bright.count() as f32 / small.len().max(1) as f32;
            Some((LampTexture::new(width, height, colours), share))
        });
    }
    let mut whole_textures: HashMap<String, Option<Vec3>> = HashMap::new();
    for &(model, mesh_index, _) in &glowing {
        if rules::task_budget::is_cancelled() {
            return Vec::new();
        }
        let mesh = &loaded.models[model].ir.meshes[mesh_index];
        let Some(tex_name) = mesh.texture.as_ref() else {
            continue;
        };
        whole_textures.entry(tex_name.clone()).or_insert_with(|| {
            let (_, _, texels) = texels(loaded.textures.get(tex_name)?, BRIGHTNESS_SIDE)?;
            let sum: Vec3 = texels.iter().map(|texel| Vec3::from_array(*texel)).sum();
            let colour = sum / sum.max_element().max(1e-6);
            colour.is_finite().then_some(colour)
        });
    }

    struct GlowingOut {
        lights: Vec<Light>,
        source: String,
        on: bool,
        room: Option<usize>,
        lit_room: Option<usize>,
    }

    let unnamed = unnamed();
    let compute_glowing = |&(model, mesh_index, on): &(usize, usize, bool)| -> Option<GlowingOut> {
        let texture = name(model, mesh_index);
        let door = doors.contains(&model);
        // A texture the data does not name is a screen or a panel
        // (`unnamed`). A door is a named kind only where the kind says
        // `door`. A texture the data
        // calls no lamp sheds nothing on a door either: the wooden gates
        // of the Sand People's huts are orange enough to pass as a force
        // field.
        let (kind, named) = match game.get(&(texture.clone(), on)) {
            Some(Some(kind)) if !door || kind.door => (kind, true),
            Some(None) => return None,
            None => (&unnamed, false),
            Some(Some(_)) => (&unnamed, false),
        };
        let placed = &loaded.models[model];
        let mesh = &placed.ir.meshes[mesh_index];
        let node: Mat4 = placement(placed) * to_mat4(&placed.ir.nodes[mesh.node].world);
        let textured = mesh.uv1.len() == mesh.positions.len();
        let (mut corners, mut corner_uv, mut area) = (Vec::new(), Vec::new(), 0.0);
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let corner = |i: u32| {
                (mesh.positions.get(i as usize))
                    .map(|p| node.transform_point3(Vec3::from_array(*p)))
            };
            let (Some(pa), Some(pb), Some(pc)) = (corner(a), corner(b), corner(c)) else {
                continue;
            };
            if textured {
                corner_uv.extend([a, b, c].map(|i| Vec2::from_array(mesh.uv1[i as usize])));
            }
            corners.extend([pa, pb, pc]);
            area += 0.5 * (pb - pa).cross(pc - pa).length();
        }
        // What looks like a light, as the survey has it: no sky or
        // backdrop, and lightmapped or bright enough.
        let room = room_of(model);
        let floorless = room.is_some_and(|room| {
            loaded.rooms[room].floor.is_empty() && loaded.rooms[room].floor_error.is_none()
        });
        if floorless || area > SKY_M2 {
            return None;
        }
        let read = lamp_textures.get(&texture).and_then(Option::as_ref);
        let lightmapped = (mesh.lightmap.as_ref()).is_some_and(|name| {
            mesh.uv2.len() == mesh.positions.len() && loaded.textures.contains_key(name)
        });
        let bright = read.is_some_and(|(_, share)| *share >= BRIGHT_SHARE);
        if !(lightmapped || bright || kind.dark) {
            return None;
        }
        let lamp_tex = read.map(|(tex, _)| tex);
        let (mut pieces, mut lamps) = parts(&corners, &corner_uv, lamp_tex, false);
        let place =
            |fitting: &[f32]| [fitting[0], fitting[1], fitting[2]].map(|v| (v * 100.0) as i32);
        let mut uncut: Option<BTreeSet<[i32; 3]>> = None;
        if pieces.iter().any(|piece| piece[10] > BEND_FROM) {
            uncut = Some(
                (pieces.iter().map(|piece| place(piece)))
                    .chain(lamps.iter().map(|lamp| place(lamp)))
                    .collect(),
            );
            (pieces, lamps) = parts(&corners, &corner_uv, lamp_tex, true);
        }
        let mut fittings: Vec<[f32; 14]> = if kind.bright {
            lamps
        } else {
            (pieces.iter())
                .map(|piece| {
                    let mut fitting = [0.0; 14];
                    fitting[..11].copy_from_slice(piece);
                    // A piece takes the colour of the lamps found on it, so
                    // a kind with `tint` sheds its texture's colour. Before,
                    // only a `bright` kind did, and the Leviathan's red
                    // lamps shed white (21 November 2026).
                    let centre = Vec3::new(piece[0], piece[1], piece[2]);
                    let on = |lamp: &&[f32; 14]| {
                        Vec3::new(lamp[0], lamp[1], lamp[2]).distance(centre)
                            <= piece[10].max(piece[6] / 2.0) + ON_PIECE
                    };
                    let colour: Vec3 = (lamps.iter().filter(on))
                        .map(|lamp| Vec3::new(lamp[11], lamp[12], lamp[13]))
                        .sum();
                    fitting[11..].copy_from_slice(&light_colour(colour).to_array());
                    fitting
                })
                .collect()
        };
        if let Some(longest) = kind.longest {
            fittings.retain(|fitting| 2.0 * fitting[10] <= longest);
        }
        if !named {
            // A small piece with no bright texel, a beacon or a crystal,
            // has its texture's own colour. So has a door's force field,
            // whose dim layers add up to a bright one.
            let small = |fitting: &[f32; 14]| {
                fitting[11].max(fitting[12]).max(fitting[13]) <= 0.0
                    && (door || fitting[6] <= UNNAMED_SMALL)
            };
            let dim = fittings.iter().any(small);
            let whole = if dim {
                mesh.texture
                    .as_ref()
                    .and_then(|name| whole_textures.get(name).copied().flatten())
            } else {
                None
            };
            if let Some(whole) = whole {
                for fitting in &mut fittings {
                    if small(fitting) {
                        fitting[11..14].copy_from_slice(&whole.to_array());
                    }
                }
            }
            // Only its bright patches shine, and no wall or backdrop does.
            // A door shines only as a force field.
            fittings.retain(|fitting| {
                let own = Vec3::new(fitting[11], fitting[12], fitting[13]);
                own.max_element() > 0.0
                    && fitting[6] <= UNNAMED_WIDEST
                    && (!door || own.max_element() - own.min_element() >= FIELD_CHROMA)
            });
        }
        let cut: Vec<bool> = (fittings.iter())
            .map(|fitting| (uncut.as_ref()).is_some_and(|uncut| !uncut.contains(&place(fitting))))
            .collect();
        let lit_room = (!fittings.is_empty())
            .then(|| {
                // A placeable's fitting lights the room it stands in.
                let at = Vec3::new(fittings[0][0], fittings[0][1], fittings[0][2]);
                room.or_else(|| room_over(loaded, at))
            })
            .flatten();
        let mut lights = Vec::new();
        lights_of(kind, &fittings, &cut, &mut lights);
        if let Some(share) = switched.get(&(model, mesh_index)) {
            for light in &mut lights {
                light.colour *= *share * SWITCHED_SHARE;
            }
        }
        Some(GlowingOut {
            lights,
            source: texture,
            on,
            room,
            lit_room,
        })
    };

    let glowing_results: Vec<Option<GlowingOut>> = if glowing.len() <= 1 {
        glowing.iter().map(compute_glowing).collect()
    } else {
        let default_workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(glowing.len());
        let (workers, _permits) = rules::task_budget::acquire_workers(default_workers);
        if workers <= 1 {
            let mut out = Vec::with_capacity(glowing.len());
            for item in &glowing {
                if rules::task_budget::is_cancelled() {
                    out.push(None);
                    continue;
                }
                out.push(compute_glowing(item));
            }
            out
        } else {
            let next = AtomicUsize::new(0);
            let slots: Vec<std::sync::Mutex<Option<GlowingOut>>> = (0..glowing.len())
                .map(|_| std::sync::Mutex::new(None))
                .collect();
            let inherited = rules::task_budget::current();
            let next_ref = &next;
            let glowing_ref = &glowing;
            let slots_ref = &slots;
            let compute_ref = &compute_glowing;
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    let inherited = inherited.clone();
                    scope.spawn(move || {
                        let _guard = inherited
                            .as_ref()
                            .map(rules::task_budget::TaskBudget::enter);
                        loop {
                            if rules::task_budget::is_cancelled() {
                                break;
                            }
                            let i = next_ref.fetch_add(1, Ordering::Relaxed);
                            if i >= glowing_ref.len() {
                                break;
                            }
                            if let Some(out) = compute_ref(&glowing_ref[i])
                                && let Ok(mut slot) = slots_ref[i].lock()
                            {
                                *slot = Some(out);
                            }
                        }
                    });
                }
            });
            slots
                .into_iter()
                .map(|slot| slot.into_inner().ok().flatten())
                .collect()
        }
    };

    if rules::task_budget::is_cancelled() {
        return Vec::new();
    }
    let mut found = Vec::new();
    // What each light is from, for `KJK_FITTED_DUMP`.
    let mut sources: Vec<String> = Vec::new();
    // Whether each light's fitting is on a placeable.
    let mut on_placeable: Vec<bool> = Vec::new();
    // The room each light is in, where it is from a room's own mesh.
    let mut rooms: Vec<Option<usize>> = Vec::new();
    // The rooms that have a fitting's light.
    let mut lit_rooms: BTreeSet<usize> = BTreeSet::new();
    for out in glowing_results.into_iter().flatten() {
        found.extend(out.lights);
        sources.resize(found.len(), out.source);
        on_placeable.resize(found.len(), out.on);
        rooms.resize(found.len(), out.room);
        lit_rooms.extend(out.lit_room);
    }
    let classic_off = !force_live && loaded.lighting_mode == Mode::Off && classic();
    found.extend(placed_for_area(
        module_of(&loaded.name),
        &loaded.level_data,
        classic_off,
    ));
    sources.resize(found.len(), "placed".to_string());
    let fittings = found.len();
    found.extend(fill(loaded, &lit_rooms));
    if rules::task_budget::is_cancelled() {
        return Vec::new();
    }
    sources.resize(found.len(), "hidden lamp".to_string());
    // Any other light is in the room whose floor lies under it.
    let known = rooms.len();
    rooms.extend(found[known..].iter().map(|_| None));
    for (light, room) in found.iter().zip(&mut rooms) {
        *room = room.or_else(|| room_over(loaded, light.at));
    }
    level(loaded, &mut found, &rooms, fittings);
    if rules::task_budget::is_cancelled() {
        return Vec::new();
    }
    let area = area_of(loaded);
    if let Some(text) = loaded.area_data.light_file() {
        remaster_lights(&area, text, &mut found, &mut sources);
    }

    if let Some(path) = dump_to {
        dump(loaded, &found, &sources, &switched, path);
    }
    on_placeable.resize(found.len(), false);
    (found.into_iter().zip(sources).zip(on_placeable))
        .map(|((light, source), on)| (light, source, on))
        .collect()
}

/// What `light` gives a surface at `at` that faces `normal`, by its
/// strongest channel, as `odyssey_fitted_lights.wesl`'s `fitted_lights` works it out.
fn gives(light: &Light, at: Vec3, normal: Option<Vec3>) -> f32 {
    let away = light.at - at;
    let to = away + light.way * (-away.dot(light.way)).clamp(-light.half, light.half);
    let distance = to.length();
    if distance >= light.radius {
        return 0.0;
    }
    let toward = to / distance.max(1e-4);
    let facing = normal.map_or(1.0, |normal| 0.3 + 0.7 * normal.dot(toward).max(0.0));
    let cone = if light.cone > 0.0 {
        let out = -light.aim.dot(toward);
        let t = ((out - (light.cone - 0.5)) / 0.6).clamp(0.0, 1.0);
        0.33 + 0.67 * t * t * (3.0 - 2.0 * t)
    } else {
        1.0
    };
    light.colour.max_element() * falloff(distance, light.radius) * facing * cone
}

/// Keeps each room about as bright as it is today. It works out what
/// each piece of a room's baked surfaces shows with the lights on
/// (`shown`, from the piece's own baked light), and holds the room to
/// `LEVEL_OVER`, `LEVEL_LIFT`, `LEVEL_HOT` and `LEVEL_PEAK`. Where a room
/// shows more, its lights are made weaker by one share, so the lamps keep
/// their pools. The faint lights have a share of their own
/// (`LEVEL_FAINT`). The rooms' hidden lamps, the lights from `hidden` on,
/// have the third share: what the fittings leave. A large room's many hidden
/// lamps were faint lights at first, and together they took the whole of the
/// faint lights' part. Its terminals then shed nothing, and the owner said
/// on 18 November 2026: "no light from this terminal for some reason".
///
/// The owner's rule is that a room's general level stays about as it is,
/// and that a hot spot reads as wrong. Each kind's strength was approved
/// in a picture of a few fittings. A room with hundreds of them, as the
/// Endar Spire's halls have, was washed out white. He walked it on 17
/// November 2026 with a first, looser form of this rule and said of its
/// halls and door openings: "too bright". He also said its screens and
/// panels gave too little light, because that form made them weaker too.
/// Maximum sampled triangles per room in `level` and `room_direct_scales`.
/// Every stock KOTOR 1 & 2 room is well below this (the largest is ~27,000);
/// high-poly modded rooms are stride-sampled so load times stay bounded.
const LEVEL_MAX_ROOM_TRIS: usize = 65_536;
/// Target total pieces per room before adaptively coarsening piece area on
/// giant outdoor rooms (e.g. swoop tracks, sky ramps, modded giant meshes).
/// Normal rooms (`<= 100,000 m²`, covering every stock indoor room in K1 & TSL)
/// keep exact `LEVEL_PIECE = 0.5 m²` resolution.
const LEVEL_ROOM_PIECE_BUDGET: f32 = 200_000.0;
/// Hard ceiling on stored lit pieces per room so pathological modded geometry
/// cannot exhaust RAM or stall loading.
const LEVEL_MAX_LIT_PIECES: usize = 200_000;
/// Maximum pieces an unlit triangle is split into on giant rooms (`> 64,000 m²`)
/// solely to average its baked lightmap brightness.
const LEVEL_GIANT_UNLIT_MAX_PIECES: usize = 64;

#[derive(Clone, Copy)]
struct LevelLight<'a> {
    light: &'a Light,
    reach_sq: f32,
    bucket: u8,
}

#[derive(Clone, Copy)]
struct LitPiece {
    size: f32,
    faint: f32,
    strong: f32,
    fill: f32,
    local: f32,
    baked_lin: f32,
}

fn light_hits_aabb(light: &Light, reach_sq: f32, low: Vec3, high: Vec3) -> bool {
    let nearest = light.at.clamp(low, high);
    nearest.distance_squared(light.at) < reach_sq
}

fn level(loaded: &LoadedScene, lights: &mut [Light], rooms: &[Option<usize>], hidden: usize) {
    if rules::task_budget::is_cancelled() || loaded.rooms.is_empty() {
        return;
    }
    // Pre-decode each unique stored lightmap once as a raw texel grid (skipping
    // the unused bright-texel percentile sort of `LampTexture::new`) so room
    // worker threads only borrow read-only maps.
    let mut lm_names: BTreeSet<&str> = BTreeSet::new();
    for view in &loaded.rooms {
        let Some(model) = view.model else {
            continue;
        };
        for mesh in &loaded.models[model].ir.meshes {
            if let Some(name) = mesh.lightmap.as_deref()
                && mesh.uv2.len() == mesh.positions.len()
                && !mesh.positions.is_empty()
                && mesh.indices.len() >= 3
            {
                lm_names.insert(name);
            }
        }
    }
    let mut maps: HashMap<&str, LampTexture> = HashMap::with_capacity(lm_names.len());
    for name in lm_names {
        if rules::task_budget::is_cancelled() {
            return;
        }
        if let Some(ir) = loaded.stored_lightmap(name)
            && let Some((width, height, map)) = texels(ir, 128)
        {
            maps.insert(name, LampTexture::raw(width, height, map));
        }
    }

    let level_lights: Vec<LevelLight<'_>> = lights
        .iter()
        .enumerate()
        .filter_map(|(index, light)| {
            if !light.at.is_finite()
                || !light.colour.is_finite()
                || !light.radius.is_finite()
                || !light.half.is_finite()
                || light.radius <= 0.0
                || light.half < 0.0
            {
                return None;
            }
            let reach = light.radius + light.half;
            let reach_sq = reach * reach;
            if !reach_sq.is_finite() {
                return None;
            }
            let bucket = if index >= hidden {
                2
            } else if light.colour.max_element() <= LEVEL_FAINT {
                0
            } else {
                1
            };
            Some(LevelLight {
                light,
                reach_sq,
                bucket,
            })
        })
        .collect();

    let compute_room = |room: usize| -> (f32, f32, f32) {
        if rules::task_budget::is_cancelled() {
            return (1.0, 1.0, 1.0);
        }
        let Some(model) = loaded.rooms[room].model else {
            return (1.0, 1.0, 1.0);
        };
        let placed = &loaded.models[model];
        let frame = placement(placed);

        // Pass 1: gather valid lightmapped meshes, their world transforms, AABBs,
        // mesh-culled lights, total room area, and lit-triangle area.
        struct PreparedMesh<'a> {
            mesh: &'a asset_odyssey::model::MeshIr,
            map: &'a LampTexture,
            node: Mat4,
            lights: Vec<LevelLight<'a>>,
        }
        let mut prepared: Vec<PreparedMesh<'_>> = Vec::new();
        let mut room_tris = 0usize;
        let mut room_area = 0.0f32;
        let mut lit_area = 0.0f32;
        for mesh in &placed.ir.meshes {
            if rules::task_budget::is_cancelled() {
                return (1.0, 1.0, 1.0);
            }
            let Some(lm_name) = mesh.lightmap.as_deref() else {
                continue;
            };
            let Some(map) = maps.get(lm_name) else {
                continue;
            };
            if mesh.uv2.len() != mesh.positions.len()
                || mesh.positions.is_empty()
                || mesh.indices.len() < 3
            {
                continue;
            }
            let node = frame * to_mat4(&placed.ir.nodes[mesh.node].world);
            let mut mesh_low = Vec3::splat(f32::INFINITY);
            let mut mesh_high = Vec3::splat(f32::NEG_INFINITY);
            for pos in &mesh.positions {
                let p = node.transform_point3(Vec3::from_array(*pos));
                if p.is_finite() {
                    mesh_low = mesh_low.min(p);
                    mesh_high = mesh_high.max(p);
                }
            }
            if !mesh_low.is_finite() || !mesh_high.is_finite() {
                continue;
            }
            let mesh_lights: Vec<LevelLight<'_>> = level_lights
                .iter()
                .copied()
                .filter(|ll| light_hits_aabb(ll.light, ll.reach_sq, mesh_low, mesh_high))
                .collect();
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let (Some(pa), Some(pb), Some(pc)) = (
                    mesh.positions.get(a as usize),
                    mesh.positions.get(b as usize),
                    mesh.positions.get(c as usize),
                ) else {
                    continue;
                };
                let wa = node.transform_point3(Vec3::from_array(*pa));
                let wb = node.transform_point3(Vec3::from_array(*pb));
                let wc = node.transform_point3(Vec3::from_array(*pc));
                if !wa.is_finite() || !wb.is_finite() || !wc.is_finite() {
                    continue;
                }
                let size = 0.5 * (wb - wa).cross(wc - wa).length();
                if !size.is_finite() || size <= 1e-6 {
                    continue;
                }
                room_tris += 1;
                room_area += size;
                if !mesh_lights.is_empty() {
                    let t_low = wa.min(wb).min(wc);
                    let t_high = wa.max(wb).max(wc);
                    if mesh_lights
                        .iter()
                        .any(|ll| light_hits_aabb(ll.light, ll.reach_sq, t_low, t_high))
                    {
                        lit_area += size;
                    }
                }
            }
            prepared.push(PreparedMesh {
                mesh,
                map,
                node,
                lights: mesh_lights,
            });
        }
        if room_area <= 0.0 || !room_area.is_finite() || room_tris == 0 {
            return (1.0, 1.0, 1.0);
        }

        let tri_stride = if room_tris > LEVEL_MAX_ROOM_TRIS {
            room_tris.div_ceil(LEVEL_MAX_ROOM_TRIS)
        } else {
            1
        };
        let tri_weight = tri_stride as f32;
        let giant_room = room_area > LEVEL_PIECE * LEVEL_ROOM_PIECE_BUDGET;
        let room_piece_area = LEVEL_PIECE.max(room_area / LEVEL_ROOM_PIECE_BUDGET);
        let lit_piece_area = LEVEL_PIECE.max(lit_area / LEVEL_ROOM_PIECE_BUDGET);
        let unlit_max_subdiv = if giant_room {
            LEVEL_GIANT_UNLIT_MAX_PIECES
        } else {
            4096
        };

        // Pass 2: accumulate unlit surface area/lightmap directly and collect
        // lit pieces (bounded in count and culled per-triangle).
        let mut unlit_area = 0.0f32;
        let mut unlit_local_sum = 0.0f32;
        let mut unlit_shown_sum = 0.0f32;
        let mut lit_pieces: Vec<LitPiece> = Vec::new();
        let mut whole: Vec<[(Vec3, Vec2, Vec3); 3]> = Vec::with_capacity(64);
        let mut tri_lights: Vec<LevelLight<'_>> = Vec::new();
        let mut tri_seen = 0usize;

        let half = |p: (Vec3, Vec2, Vec3), q: (Vec3, Vec2, Vec3)| {
            ((p.0 + q.0) * 0.5, (p.1 + q.1) * 0.5, p.2 + q.2)
        };

        for pm in &prepared {
            if rules::task_budget::is_cancelled() {
                return (1.0, 1.0, 1.0);
            }
            let mesh = pm.mesh;
            let map = pm.map;
            let node = pm.node;
            let corner = |i: u32| {
                let at = node.transform_point3(Vec3::from_array(*mesh.positions.get(i as usize)?));
                if !at.is_finite() {
                    return None;
                }
                let uv = Vec2::from_array(mesh.uv2[i as usize]);
                let normal = (mesh.normals.get(i as usize))
                    .map_or(Vec3::ZERO, |n| node.transform_vector3(Vec3::from_array(*n)));
                Some((
                    at,
                    uv,
                    if normal.is_finite() {
                        normal
                    } else {
                        Vec3::ZERO
                    },
                ))
            };
            for &[ia, ib, ic] in mesh.indices.as_chunks::<3>().0 {
                let (Some(a), Some(b), Some(c)) = (corner(ia), corner(ib), corner(ic)) else {
                    continue;
                };
                let tri_size = 0.5 * (b.0 - a.0).cross(c.0 - a.0).length();
                if !tri_size.is_finite() || tri_size <= 1e-6 {
                    continue;
                }
                let idx = tri_seen;
                tri_seen += 1;
                if !idx.is_multiple_of(tri_stride) {
                    continue;
                }
                if (idx & 255) == 0 && rules::task_budget::is_cancelled() {
                    return (1.0, 1.0, 1.0);
                }

                tri_lights.clear();
                if !pm.lights.is_empty() {
                    let t_low = a.0.min(b.0).min(c.0);
                    let t_high = a.0.max(b.0).max(c.0);
                    for &ll in &pm.lights {
                        if light_hits_aabb(ll.light, ll.reach_sq, t_low, t_high) {
                            tri_lights.push(ll);
                        }
                    }
                }

                whole.clear();
                whole.push([a, b, c]);
                if tri_lights.is_empty() {
                    // Unlit triangle: sample at `room_piece_area` (exact `0.5 m²`
                    // on normal rooms; adaptively coarsened on giant outdoor/modded
                    // rooms) directly into the unlit lightmap baseline.
                    let mut emitted = 0usize;
                    let mut iters = 0usize;
                    let max_iters = unlit_max_subdiv.saturating_mul(2).saturating_add(8);
                    while let Some([a, b, c]) = whole.pop() {
                        iters += 1;
                        let size = 0.5 * (b.0 - a.0).cross(c.0 - a.0).length();
                        if !size.is_finite() || size <= 1e-6 {
                            continue;
                        }
                        if size > room_piece_area
                            && emitted + whole.len() < unlit_max_subdiv
                            && iters < max_iters
                        {
                            let (ab, bc, ca) = (half(a, b), half(b, c), half(c, a));
                            whole.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
                            continue;
                        }
                        emitted += 1;
                        let w_size = size * tri_weight;
                        let local = brightness(&map.at(((a.1 + b.1 + c.1) / 3.0).to_array()));
                        if local <= 1.0 {
                            unlit_area += w_size;
                            unlit_local_sum += w_size * local;
                            unlit_shown_sum += w_size * (0.5 * local);
                        } else {
                            lit_pieces.push(LitPiece {
                                size: w_size,
                                faint: 0.0,
                                strong: 0.0,
                                fill: 0.0,
                                local,
                                baked_lin: (local * 0.5).powf(2.2),
                            });
                        }
                    }
                    continue;
                }

                let remaining_lit = LEVEL_MAX_LIT_PIECES.saturating_sub(lit_pieces.len());
                let max_subdiv = remaining_lit.clamp(1, 4096);
                let mut emitted = 0usize;
                let mut iters = 0usize;
                let max_iters = max_subdiv.saturating_mul(2).saturating_add(8);
                while let Some([a, b, c]) = whole.pop() {
                    iters += 1;
                    let front = (b.0 - a.0).cross(c.0 - a.0);
                    let size = 0.5 * front.length();
                    if !size.is_finite() || size <= 1e-6 {
                        continue;
                    }
                    if size > lit_piece_area
                        && emitted + whole.len() < max_subdiv
                        && iters < max_iters
                    {
                        let s_low = a.0.min(b.0).min(c.0);
                        let s_high = a.0.max(b.0).max(c.0);
                        let sub_lit = tri_lights
                            .iter()
                            .any(|ll| light_hits_aabb(ll.light, ll.reach_sq, s_low, s_high));
                        if sub_lit || (!giant_room && size > room_piece_area) {
                            let (ab, bc, ca) = (half(a, b), half(b, c), half(c, a));
                            whole.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
                            continue;
                        }
                        // On giant rooms, fold sub-triangles completely outside
                        // every light straight into the unlit baseline without
                        // refining them further.
                        emitted += 1;
                        let w_size = size * tri_weight;
                        let local = brightness(&map.at(((a.1 + b.1 + c.1) / 3.0).to_array()));
                        if local <= 1.0 {
                            unlit_area += w_size;
                            unlit_local_sum += w_size * local;
                            unlit_shown_sum += w_size * (0.5 * local);
                        } else {
                            lit_pieces.push(LitPiece {
                                size: w_size,
                                faint: 0.0,
                                strong: 0.0,
                                fill: 0.0,
                                local,
                                baked_lin: (local * 0.5).powf(2.2),
                            });
                        }
                        continue;
                    }
                    emitted += 1;
                    let (middle, normal) =
                        ((a.0 + b.0 + c.0) / 3.0, (a.2 + b.2 + c.2).try_normalize());
                    let local = brightness(&map.at(((a.1 + b.1 + c.1) / 3.0).to_array()));
                    let (mut faint, mut strong, mut fill) = (0.0f32, 0.0f32, 0.0f32);
                    for ll in &tri_lights {
                        let given = gives(ll.light, middle, normal);
                        match ll.bucket {
                            0 => faint += given,
                            1 => strong += given,
                            _ => fill += given,
                        }
                    }
                    let w_size = size * tri_weight;
                    if faint == 0.0 && strong == 0.0 && fill == 0.0 && local <= 1.0 {
                        unlit_area += w_size;
                        unlit_local_sum += w_size * local;
                        unlit_shown_sum += w_size * (0.5 * local);
                    } else {
                        lit_pieces.push(LitPiece {
                            size: w_size,
                            faint,
                            strong,
                            fill,
                            local,
                            baked_lin: (local * 0.5).powf(2.2),
                        });
                    }
                }
            }
        }

        let lit_total_area: f32 = lit_pieces.iter().map(|p| p.size).sum();
        let area = unlit_area + lit_total_area;
        if area <= 0.0 || !area.is_finite() {
            return (1.0, 1.0, 1.0);
        }
        // What the room shows today, over all its surfaces.
        let lit_local_sum: f32 = lit_pieces.iter().map(|p| p.size * p.local).sum();
        let today = (unlit_local_sum + lit_local_sum) / area;
        let bright = (today - LEVEL_BRIGHT.0) / (LEVEL_BRIGHT.1 - LEVEL_BRIGHT.0);
        let hot_most = LEVEL_HOT + (LEVEL_HOT_BRIGHT - LEVEL_HOT) * bright.clamp(0.0, 1.0);
        let all_limit = (LEVEL_OVER * today).max(LEVEL_LIFT) * area;
        let hot_area_limit = LEVEL_HOT_SHARE * area;
        let peak_area_limit = LEVEL_PEAK_SHARE * area;

        // Exact streaming check equivalent to sorting all pieces descending by
        // `shown(local, given)` and comparing `all`, the 95th-percentile `hot`,
        // and the 99th-percentile `peak` — with zero heap allocations and zero
        // sorting.
        let fits = |low: f32, share: f32, last: f32, part: f32| -> bool {
            let hot_cut = part * hot_most;
            let peak_cut = part * LEVEL_PEAK * hot_most;
            let hot_lin = hot_cut.max(0.0).powf(2.2);
            let peak_lin = peak_cut.max(0.0).powf(2.2);
            let mut sum_shown = unlit_shown_sum;
            let mut over_hot = 0.0f32;
            let mut over_peak = 0.0f32;
            for p in &lit_pieces {
                let given = low * p.faint + share * p.strong + last * p.fill;
                if given < 0.0 {
                    // Matches original `shown(local, given)` where a negative
                    // lamp produces NaN and fails the fit check.
                    return false;
                }
                let (lin, s) = if given == 0.0 {
                    (p.baked_lin, 0.5 * p.local)
                } else {
                    let lin = p.baked_lin + (0.8 * given).powf(2.2);
                    if lin > hot_lin {
                        over_hot += p.size;
                        if over_hot >= hot_area_limit {
                            return false;
                        }
                    }
                    if lin > peak_lin {
                        over_peak += p.size;
                        if over_peak >= peak_area_limit {
                            return false;
                        }
                    }
                    (lin, lin.powf(1.0 / 2.2))
                };
                if given == 0.0 {
                    if lin > hot_lin {
                        over_hot += p.size;
                        if over_hot >= hot_area_limit {
                            return false;
                        }
                    }
                    if lin > peak_lin {
                        over_peak += p.size;
                        if over_peak >= peak_area_limit {
                            return false;
                        }
                    }
                }
                sum_shown += p.size * s;
                if sum_shown > all_limit {
                    return false;
                }
            }
            true
        };
        // The most of 0 to 1 that `fits`.
        let most = |fits: &dyn Fn(f32) -> bool| {
            if fits(1.0) {
                return 1.0;
            }
            let (mut low, mut high) = (0.0f32, 1.0f32);
            for _ in 0..12 {
                let middle = (low + high) / 2.0;
                if fits(middle) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            low
        };
        // The faint lights first, alone, in their part of what the room
        // may show. Then the other fittings with them, and the hidden
        // lamps last.
        let low = most(&|low| fits(low, 0.0, 0.0, LEVEL_FAINT_PART));
        let share = most(&|share| fits(low, share, 0.0, 1.0));
        let last = most(&|last| fits(low, share, last, 1.0));
        (low, share, last)
    };

    let room_count = loaded.rooms.len();
    let kept: Vec<(f32, f32, f32)> = if room_count <= 1 {
        (0..room_count).map(compute_room).collect()
    } else {
        let default_workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(room_count);
        let (workers, _permits) = rules::task_budget::acquire_workers(default_workers);
        if workers <= 1 {
            (0..room_count).map(compute_room).collect()
        } else {
            let next = AtomicUsize::new(0);
            let slots: Vec<std::sync::Mutex<(f32, f32, f32)>> = (0..room_count)
                .map(|_| std::sync::Mutex::new((1.0, 1.0, 1.0)))
                .collect();
            let inherited = rules::task_budget::current();
            let next_ref = &next;
            let slots_ref = &slots;
            let compute_ref = &compute_room;
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    let inherited = inherited.clone();
                    scope.spawn(move || {
                        let _guard = inherited
                            .as_ref()
                            .map(rules::task_budget::TaskBudget::enter);
                        loop {
                            if rules::task_budget::is_cancelled() {
                                break;
                            }
                            let room = next_ref.fetch_add(1, Ordering::Relaxed);
                            if room >= room_count {
                                break;
                            }
                            let result = compute_ref(room);
                            if let Ok(mut slot) = slots_ref[room].lock() {
                                *slot = result;
                            }
                        }
                    });
                }
            });
            slots
                .into_iter()
                .map(|slot| slot.into_inner().unwrap_or((1.0, 1.0, 1.0)))
                .collect()
        }
    };

    if rules::task_budget::is_cancelled() {
        return;
    }

    let mut said: Vec<String> = Vec::new();
    for (room, &(low, share, last)) in kept.iter().enumerate() {
        if low < 1.0 || share < 1.0 || last < 1.0 {
            said.push(format!(
                "{} {share:.2} (faint {low:.2}, hidden {last:.2})",
                loaded.rooms[room].name
            ));
        }
    }
    for (index, (light, room)) in lights.iter_mut().zip(rooms).enumerate() {
        if let Some(room) = room {
            let (low, share, last) = kept[*room];
            light.colour *= if index >= hidden {
                last
            } else if light.colour.max_element() > LEVEL_FAINT {
                share
            } else {
                low
            };
        }
    }
    if !said.is_empty() {
        bevy::log::info!(
            "fitted lights: rooms whose lights are made weaker, and what they keep: {}",
            said.join(", ")
        );
    }
}

/// `KJK_FITTED_DUMP=<file>`: every textured mesh of the rooms and
/// placeables (its model, texture, glow, middle and size) and every fitted
/// light (what it is from, its place, colour and reach), a line each, to
/// find why a fitting gives no light. Each light also has a line that
/// starts with `fitted`, which `kjk detail-bake --lights` reads. It holds,
/// in full precision and in game space, the light's place (3 numbers), its
/// colour (3), its radius, the way a strip runs (3), half the strip's
/// length, the way the light shines (3) and its cone. The lights are
/// written after `level` has made them weaker, so they are the lights the
/// shader's grid is built from. A room's lamp that shines although the
/// files do not set it to glow (`switched_on`) has a line that starts with
/// `switched`: its model, the number of its mesh in the model, and how much
/// it shines. The bake lets such a lamp glow as the game does.
fn dump(
    loaded: &LoadedScene,
    lights: &[Light],
    sources: &[String],
    switched: &BTreeMap<(usize, usize), f32>,
    path: &str,
) {
    use std::fmt::Write;
    let mut text = String::new();
    for ((model, mesh), share) in switched {
        let _ = writeln!(
            text,
            "switched {} {mesh} {share}",
            loaded.models[*model].ir.name
        );
    }
    for placed in &loaded.models {
        let frame = placement(placed);
        // The game's own lamps, from the models' light nodes, to compare
        // with the fitted lights (`light_probes::lamps_off`): the model, where
        // the lamp stands, its colour, its radius, its multiplier, and
        // whether it only brightens the ambient.
        for light in &placed.ir.lights {
            let at =
                (frame * to_mat4(&placed.ir.nodes[light.node].world)).transform_point3(Vec3::ZERO);
            let _ = writeln!(
                text,
                "lamp {} {} {} {} {} {} {} {} {} {}",
                placed.ir.name,
                at.x,
                at.y,
                at.z,
                light.color[0],
                light.color[1],
                light.color[2],
                light.radius,
                light.multiplier,
                u8::from(light.ambient_only)
            );
        }
        for mesh in &placed.ir.meshes {
            let Some(texture) = mesh.texture.as_deref() else {
                continue;
            };
            let node = frame * to_mat4(&placed.ir.nodes[mesh.node].world);
            let corners =
                (mesh.positions.iter()).map(|p| node.transform_point3(Vec3::from_array(*p)));
            let low = corners.clone().fold(Vec3::MAX, Vec3::min);
            let high = corners.fold(Vec3::MIN, Vec3::max);
            let _ = writeln!(
                text,
                "mesh {} {texture} glow {:?} lightmap {:?} middle {:.1?} size {:.1?}",
                placed.ir.name,
                mesh.self_illum,
                mesh.lightmap,
                ((low + high) / 2.0).to_array(),
                (high - low).to_array()
            );
        }
    }
    for (light, source) in lights.iter().zip(sources) {
        let _ = writeln!(
            text,
            "light {source} at {:.1?} colour {:.2?} reach {:.1} half {:.1} cone {:.1}",
            light.at.to_array(),
            light.colour.to_array(),
            light.radius,
            light.half,
            light.cone
        );
    }
    for light in lights {
        let numbers = [
            light.at.to_array(),
            light.colour.to_array(),
            [light.radius, 0.0, 0.0],
            light.way.to_array(),
            [light.half, 0.0, 0.0],
            light.aim.to_array(),
            [light.cone, 0.0, 0.0],
        ];
        let line: Vec<String> = (numbers.iter().zip([3, 3, 1, 3, 1, 3, 1]))
            .flat_map(|(values, count)| values[..count].iter().map(|v| format!("{v}")))
            .collect();
        let _ = writeln!(text, "fitted {}", line.join(" "));
    }
    if let Err(error) = std::fs::write(path, text) {
        bevy::log::warn!("KJK_FITTED_DUMP: {path}: {error}");
    }
}

/// The room whose floor lies under `at` (game space).
fn room_over(loaded: &LoadedScene, at: Vec3) -> Option<usize> {
    if !at.is_finite() {
        return None;
    }
    let side =
        |a: &[f32; 3], b: &[f32; 3]| (b[0] - a[0]) * (at.y - a[1]) - (b[1] - a[1]) * (at.x - a[0]);
    (loaded.rooms.iter()).position(|room| {
        room.floor.iter().any(|[a, b, c]| {
            let sides = [side(a, b), side(b, c), side(c, a)];
            sides.iter().all(|v| *v >= 0.0) || sides.iter().all(|v| *v <= 0.0)
        })
    })
}

/// The rooms' hidden lamps as lights that reach the rooms. Each room has
/// its own strength, which puts back the half of that room's baked light.
/// One strength for the
/// whole area made a room with many far-reaching lamps, the Harbinger's
/// medical bay, twice as bright as it is today (the owner, 17 November
/// 2026: "this area is too bright").
fn fill(loaded: &LoadedScene, lit_rooms: &BTreeSet<usize>) -> Vec<Light> {
    // Each room's lamps that are not ambient only: its room, its place,
    // its radius and its colour as it lights a room.
    let mut lamps: Vec<(usize, Vec3, f32, Vec3)> = Vec::new();
    for (room, view) in loaded.rooms.iter().enumerate() {
        let Some(placed) = view.model.map(|model| &loaded.models[model]) else {
            continue;
        };
        let frame = placement(placed);
        for light in placed.ir.lights.iter().filter(|light| !light.ambient_only) {
            let at =
                (frame * to_mat4(&placed.ir.nodes[light.node].world)).transform_point3(Vec3::ZERO);
            let mut sorted = light.color;
            sorted.sort_by(f32::total_cmp);
            let strong = sorted[2] > 2.0 * sorted[1];
            let power = Vec3::from_array(light.color)
                * light.multiplier
                * if strong { STRONG_COLOUR } else { 1.0 };
            if at.is_finite() && light.radius.is_finite() && light.radius > 0.0 && power.is_finite()
            {
                lamps.push((room, at, light.radius, power));
            }
        }
    }
    let mut found = Vec::new();
    let mut said: Vec<String> = Vec::new();
    for (room, view) in loaded.rooms.iter().enumerate() {
        if rules::task_budget::is_cancelled() {
            return Vec::new();
        }
        let own: Vec<&(usize, Vec3, f32, Vec3)> =
            lamps.iter().filter(|lamp| lamp.0 == room).collect();
        let Some(placed) = view.model.map(|model| &loaded.models[model]) else {
            continue;
        };
        if own.is_empty() {
            continue;
        }
        // The mean brightness of the room's lightmaps.
        let names: BTreeSet<&String> = (placed.ir.meshes.iter())
            .filter_map(|mesh| mesh.lightmap.as_ref())
            .collect();
        let (mut sum, mut count) = (0.0, 0usize);
        for name in names {
            let read = (loaded.stored_lightmap(name)).and_then(|ir| texels(ir, BRIGHTNESS_SIDE));
            if let Some((_, _, map)) = read {
                sum += map.iter().map(brightness).sum::<f32>();
                count += map.len();
            }
        }
        if count == 0 {
            continue;
        }
        let mean = sum / count as f32;
        // What every lamp of the area gives under a usual lamp of the room.
        let mut under: Vec<f32> = (own.iter())
            .map(|(_, at, ..)| {
                let below = *at - Vec3::Z * FILL_UNDER;
                (lamps.iter())
                    .map(|(_, other, radius, power)| {
                        power.max_element() * falloff(below.distance(*other), *radius)
                    })
                    .sum()
            })
            .collect();
        under.sort_by(f32::total_cmp);
        let middle = under[under.len() / 2];
        if middle <= 0.0 {
            continue;
        }
        let kept = if lit_rooms.contains(&room) {
            FILL_BESIDE
        } else {
            1.0
        };
        let scale = (FILL_GAIN * mean / 2.0 / middle).clamp(FILL_RANGE.0, FILL_RANGE.1) * kept;
        said.push(format!("{} {scale:.2}", view.name));
        found.extend(own.iter().map(|(_, at, radius, power)| Light {
            at: *at,
            colour: *power * scale,
            radius: *radius,
            way: Vec3::ZERO,
            half: 0.0,
            aim: Vec3::ZERO,
            cone: 0.0,
            air: 1.0,
            bright: false,
        }));
    }
    bevy::log::info!(
        "fitted lights: {} hidden lamps, each room's strength: {}",
        found.len(),
        said.join(", ")
    );
    found
}

/// A texel whose strongest channel is at least this (0 to 1, as stored) is
/// part of a lamp's bright face. The trial shader keeps a surface's own
/// glow from about here up (`dull_glow` in `odyssey.wesl`).
const LAMP_TEXEL: f32 = 0.75;
const LAMP_TOP: f32 = 0.88;
/// The longest side at which a lamp's texture is read (texels).
pub const LAMP_TEXTURE: usize = 128;
/// A welded piece with at least this share of its face bright is one lamp
/// as it is.
const WHOLE: f32 = 0.9;
/// A welded piece with less than this share of its face bright is taken
/// as it is too: its few bright texels are no lamp.
const DIM: f32 = 0.1;
/// How many places of one welded piece are tried for bright texels, and
/// how many for a first rough look.
const SPOTS: usize = 30_000;
const ROUGH_SPOTS: usize = 1_500;
/// The least distance between those places (metres).
const SPOT_FINEST: f32 = 0.01;
/// A bright patch smaller than this share of its piece's largest is a
/// speck (a rivet, a status light) and no lamp.
const SPECK: f32 = 0.15;
/// A lamp whose facing rises by at least `TILTED_UP` of its length and by
/// less than `STRAIGHT_UP` shines level (`parts`).
const TILTED_UP: f32 = 0.6;
const STRAIGHT_UP: f32 = 0.95;
/// How far a place may lie from where its texture coordinates put it, as
/// a share of the repeat's size, and still be in the same repeat as the
/// repeat's first place. A curved face bends away a little.
const SAME_REPEAT: f32 = 0.25;
/// Bright patches of one piece whose middles are nearer than this are one
/// lamp (metres). The tubes of one fitting are a few decimetres apart.
/// Lamps that light pools of their own are a metre apart or more.
const ONE_LAMP: f32 = 0.6;
/// A lamp at least this many times longer than thick is a tube, and a
/// tube is no thicker than `TUBE_THICK` metres.
const SLENDER: f32 = 2.0;
const TUBE_THICK: f32 = 0.5;
/// Two tubes that lie end to end are one lamp when the gap between them is
/// at most this share of their thickness, and at most `JOIN_GAP` metres: a
/// clamp at a tube's middle cuts it in two.
const JOIN_THICK: f32 = 0.4;
const JOIN_GAP: f32 = 0.08;

/// A lamp's texture and how bright a texel of it must be to be part of
/// the lamp's bright face: its strongest channel at least `LAMP_TEXEL`,
/// and at least `LAMP_TOP` of the texture's brightest texels (the top
/// fiftieth), so a white tube on a light grey panel is told from the panel.
pub struct LampTexture {
    width: usize,
    height: usize,
    texels: Vec<[f32; 3]>,
    bright: f32,
}

impl LampTexture {
    /// A texture of `width` by `height` texels, row by row, each 0 to 1
    /// as stored.
    pub fn new(width: usize, height: usize, texels: Vec<[f32; 3]>) -> LampTexture {
        let mut tops: Vec<f32> = (texels.iter())
            .map(|texel| texel[0].max(texel[1]).max(texel[2]))
            .collect();
        let top = if tops.is_empty() {
            1.0
        } else {
            let idx = tops.len() * 49 / 50;
            *tops.select_nth_unstable_by(idx, f32::total_cmp).1
        };
        LampTexture {
            width,
            height,
            texels,
            bright: LAMP_TEXEL.max(LAMP_TOP * top),
        }
    }

    /// A texture grid for pure UV lookups (such as lightmaps in `level`),
    /// without computing the bright-texel threshold.
    fn raw(width: usize, height: usize, texels: Vec<[f32; 3]>) -> LampTexture {
        LampTexture {
            width,
            height,
            texels,
            bright: 1.0,
        }
    }

    /// The texel at `uv`, nearest, repeating.
    fn at(&self, uv: [f32; 2]) -> [f32; 3] {
        if self.width == 0 || self.height == 0 || self.texels.is_empty() {
            return [0.0; 3];
        }
        let u = if uv[0].is_finite() { uv[0] } else { 0.0 };
        let v = if uv[1].is_finite() { uv[1] } else { 0.0 };
        let x = ((u * self.width as f32).floor() as i64).rem_euclid(self.width as i64);
        let y = ((v * self.height as f32).floor() as i64).rem_euclid(self.height as i64);
        self.texels[y as usize * self.width + x as usize]
    }
}

/// A place on a mesh's face whose texel is bright.
struct Spot {
    at: Vec3,
    /// Its texture coordinates, and how far a step of 1 in each moves it on
    /// the face (zeros where the face's texture coordinates are a line).
    uv: Vec2,
    across: [Vec3; 2],
    /// The face's front there, of length 1.
    front: Vec3,
    /// How much of the face it stands for (square metres).
    area: f32,
    colour: Vec3,
}

/// One lamp of a mesh, as `Glow::parts` gives it.
struct Found {
    area: f32,
    centre: Vec3,
    facing: Vec3,
    /// The way it is longest and half its length that way.
    way: Vec3,
    half: f32,
    /// How far it reaches across that way (metres).
    thick: f32,
    colour: Vec3,
}

impl Found {
    fn part(&self) -> [f32; 14] {
        [
            self.centre.x,
            self.centre.y,
            self.centre.z,
            self.facing.x,
            self.facing.y,
            self.facing.z,
            self.area.sqrt(),
            self.way.x,
            self.way.y,
            self.way.z,
            self.half,
            self.colour.x,
            self.colour.y,
            self.colour.z,
        ]
    }
}

/// How far `points` reach from the line through `centre` along `way`,
/// both sides together.
fn thickness(points: &[Vec3], centre: Vec3, way: Vec3) -> f32 {
    2.0 * points
        .iter()
        .map(|point| {
            let off = *point - centre;
            (off - way * off.dot(way)).length()
        })
        .fold(0.0, f32::max)
}

/// A welded piece as one lamp: what `parts` gave before it read textures.
fn whole(piece: &[Vec3]) -> Option<Found> {
    let (mut area, mut centre, mut facing) = (0.0f32, Vec3::ZERO, Vec3::ZERO);
    for triangle in piece.as_chunks::<3>().0 {
        if !triangle[0].is_finite() || !triangle[1].is_finite() || !triangle[2].is_finite() {
            continue;
        }
        let front = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]);
        let size = 0.5 * front.length();
        if !size.is_finite() {
            continue;
        }
        area += size;
        centre += size * (triangle[0] + triangle[1] + triangle[2]) / 3.0;
        facing += 0.5 * front;
    }
    if area <= 0.0 || !area.is_finite() {
        return None;
    }
    let (centre, facing) = (centre / area, facing / area);
    let [lx, ly, lz, half] = longest(piece, centre);
    let way = Vec3::new(lx, ly, lz);
    Some(Found {
        area,
        centre,
        facing,
        way,
        half,
        thick: thickness(piece, centre, way),
        colour: Vec3::ZERO,
    })
}

/// Bright texels' colours as a light's colour: the strongest channel is 1.
/// `sum` is their colours added up, each weighed by how coloured it is, so
/// a tube's white middle does not wash out its red rim.
fn light_colour(sum: Vec3) -> Vec3 {
    let top = sum.max_element();
    if top > 0.0 { sum / top } else { Vec3::ZERO }
}

/// The bright places of a welded piece, given its triangles' corners and
/// texture coordinates three by three, and how far apart the places are
/// (metres). About `budget` places are tried at most. Where that allows,
/// they lie closer than half a texel.
fn bright_spots(
    piece: &[Vec3],
    uv: &[Vec2],
    texture: &LampTexture,
    budget: usize,
) -> (Vec<Spot>, f32) {
    let bright = texture.bright;
    let size = Vec2::new(texture.width as f32, texture.height as f32);
    let (mut total, mut texel) = (0.0f32, f32::MAX);
    for (corners, uv) in piece.as_chunks::<3>().0.iter().zip(uv.as_chunks::<3>().0) {
        let area = 0.5
            * (corners[1] - corners[0])
                .cross(corners[2] - corners[0])
                .length();
        let texels = 0.5
            * ((uv[1] - uv[0]) * size)
                .perp_dot((uv[2] - uv[0]) * size)
                .abs();
        total += area;
        if area > 1e-8 && texels > 1e-6 {
            texel = texel.min((area / texels).sqrt());
        }
    }
    let step = (if texel == f32::MAX { 0.05 } else { 0.4 * texel })
        .max(SPOT_FINEST)
        .max((total / budget.max(1) as f32).sqrt());
    if !step.is_finite() || step <= 0.0 {
        return (Vec::new(), SPOT_FINEST);
    }
    let max_attempts = budget
        .saturating_mul(4)
        .max((piece.len() / 3).saturating_mul(4))
        .max(120_000);
    let mut attempts = 0usize;
    let mut spots = Vec::new();
    for (corners, uv) in piece.as_chunks::<3>().0.iter().zip(uv.as_chunks::<3>().0) {
        if attempts >= max_attempts || rules::task_budget::is_cancelled() {
            break;
        }
        if !corners[0].is_finite() || !corners[1].is_finite() || !corners[2].is_finite() {
            continue;
        }
        // Rows of places along the triangle's longest side, up to the
        // corner across from it.
        let side = |k: usize| (corners[(k + 1) % 3] - corners[k]).length_squared();
        let first = (0..3)
            .max_by(|a, b| side(*a).total_cmp(&side(*b)))
            .unwrap_or(0);
        let [a, b, c] = [first, (first + 1) % 3, (first + 2) % 3];
        let (along, up) = (corners[b] - corners[a], corners[c] - corners[a]);
        let front = along.cross(up);
        let area = 0.5 * front.length();
        let base = along.length();
        if !area.is_finite() || area <= 1e-10 || !base.is_finite() || base <= 0.0 {
            continue;
        }
        let front = front.normalize();
        let (du, dv) = (uv[b] - uv[a], uv[c] - uv[a]);
        let turn = du.perp_dot(dv);
        let moves = if turn.abs() > 1e-9 {
            [
                (along * dv.y - up * du.y) / turn,
                (up * du.x - along * dv.x) / turn,
            ]
        } else {
            [Vec3::ZERO; 2]
        };
        let rows = ((2.0 * area / base / step).ceil() as usize).clamp(1, max_attempts);
        let across = (base / step).ceil().min(max_attempts as f32);
        'tri: for row in 0..rows {
            let (low, high) = (row as f32 / rows as f32, (row + 1) as f32 / rows as f32);
            let t = 0.5 * (low + high);
            let count = ((across * (1.0 - t)).ceil() as usize).clamp(1, max_attempts);
            let each = area * ((1.0 - low).powi(2) - (1.0 - high).powi(2)) / count as f32;
            for at in 0..count {
                if attempts >= max_attempts {
                    break 'tri;
                }
                attempts += 1;
                let s = (at as f32 + 0.5) / count as f32 * (1.0 - t);
                let at_uv = uv[a] + (uv[b] - uv[a]) * s + (uv[c] - uv[a]) * t;
                let colour = Vec3::from_array(texture.at(at_uv.to_array()));
                if colour.max_element() >= bright {
                    spots.push(Spot {
                        at: corners[a] + along * s + up * t,
                        uv: at_uv,
                        across: moves,
                        front,
                        area: each,
                        colour,
                    });
                }
            }
        }
    }
    (spots, step)
}

/// The lamps among a piece's bright places: places nearer each other than
/// one and a half `step` are one lamp. Specks are left out.
fn patches(spots: &[Spot], step: f32) -> Vec<Found> {
    if spots.is_empty() {
        return Vec::new();
    }
    let reach = 1.5 * step;
    let reach_sq = reach * reach;
    let inv_reach = 1.0 / reach;
    let cell = |at: Vec3| (at * inv_reach).floor().as_ivec3().to_array();
    let mut cells: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    for (index, spot) in spots.iter().enumerate() {
        cells.entry(cell(spot.at)).or_default().push(index);
    }
    let mut parent: Vec<usize> = (0..spots.len()).collect();
    // Visit each cell once and only its 13 forward neighbor cells (symmetric
    // undirected relation), skipping pairs that already share a component root.
    const FORWARD_NEIGHBORS: [[i32; 3]; 13] = [
        [1, 0, 0],
        [-1, 1, 0],
        [0, 1, 0],
        [1, 1, 0],
        [-1, -1, 1],
        [0, -1, 1],
        [1, -1, 1],
        [-1, 0, 1],
        [0, 0, 1],
        [1, 0, 1],
        [-1, 1, 1],
        [0, 1, 1],
        [1, 1, 1],
    ];
    for (&[x, y, z], list) in &cells {
        for (i, &a) in list.iter().enumerate() {
            let a_at = spots[a].at;
            let mut ra = find(&mut parent, a);
            for &b in &list[i + 1..] {
                let rb = find(&mut parent, b);
                if ra != rb && spots[b].at.distance_squared(a_at) <= reach_sq {
                    parent[rb] = ra;
                    ra = find(&mut parent, ra);
                }
            }
        }
        for [dx, dy, dz] in FORWARD_NEIGHBORS {
            let Some(others) = cells.get(&[x + dx, y + dy, z + dz]) else {
                continue;
            };
            for &a in list {
                let a_at = spots[a].at;
                let mut ra = find(&mut parent, a);
                for &b in others {
                    let rb = find(&mut parent, b);
                    if ra != rb && spots[b].at.distance_squared(a_at) <= reach_sq {
                        parent[rb] = ra;
                        ra = find(&mut parent, ra);
                    }
                }
            }
        }
    }
    // A lamp's texture shows one fitting, so the patches of one repeat of
    // it are one lamp: the four tubes of a panel. Two faces may show the
    // same repeat at two places, so a place joins the repeat's first place
    // only where it lies as the texture coordinates say it should.
    struct RepeatFirst {
        index: usize,
        origin: Vec3,
        u: Vec3,
        v: Vec3,
        thresh_sq: f32,
    }
    impl RepeatFirst {
        fn matches(&self, spot: &Spot) -> bool {
            let pred = self.origin + self.u * spot.uv.x + self.v * spot.uv.y;
            spot.at.distance_squared(pred) <= self.thresh_sq
        }
    }
    struct RepeatBucket {
        firsts: Vec<RepeatFirst>,
        last_hit: usize,
    }
    let mut repeats: HashMap<[i32; 2], RepeatBucket> = HashMap::new();
    for (index, spot) in spots.iter().enumerate() {
        let bucket = repeats
            .entry(spot.uv.floor().as_ivec2().to_array())
            .or_insert_with(|| RepeatBucket {
                firsts: Vec::new(),
                last_hit: 0,
            });
        // Spots are generated triangle by triangle, so consecutive spots almost
        // always hit the same repeat entry as the previous spot in this tile.
        let matched = if let Some(rf) = bucket.firsts.get(bucket.last_hit)
            && rf.matches(spot)
        {
            Some(rf.index)
        } else {
            let mut found_hit = None;
            for (pos, rf) in bucket.firsts.iter().enumerate() {
                if pos != bucket.last_hit && rf.matches(spot) {
                    bucket.last_hit = pos;
                    found_hit = Some(rf.index);
                    break;
                }
            }
            found_hit
        };
        match matched {
            Some(first) => {
                let (a, b) = (find(&mut parent, first), find(&mut parent, index));
                parent[b] = a;
            }
            None => {
                // Only record spots with a valid UV-to-world basis; degenerate-UV
                // spots (`across == ZERO`, `thresh == 0`) can never match any other
                // distinct spot and would otherwise turn `firsts` into an O(N^2) scan.
                let [u, v] = spot.across;
                let thresh = SAME_REPEAT * u.length().max(v.length());
                if thresh > 1e-6 && thresh.is_finite() {
                    let origin = spot.at - u * spot.uv.x - v * spot.uv.y;
                    if origin.is_finite() {
                        bucket.last_hit = bucket.firsts.len();
                        bucket.firsts.push(RepeatFirst {
                            index,
                            origin,
                            u,
                            v,
                            thresh_sq: thresh * thresh,
                        });
                    }
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..spots.len() {
        groups
            .entry(find(&mut parent, index))
            .or_default()
            .push(index);
    }
    // Patches whose middles are near each other are one lamp too: the
    // dots of a grille whose texture repeats every few centimetres.
    let middles: Vec<(usize, Vec3)> = (groups.iter())
        .map(|(root, group)| {
            let area: f32 = group.iter().map(|&index| spots[index].area).sum();
            let middle: Vec3 = (group.iter())
                .map(|&index| spots[index].area * spots[index].at)
                .sum();
            (*root, middle / area)
        })
        .collect();
    if middles.len() <= 64 {
        for (at, (root, middle)) in middles.iter().enumerate() {
            for (other, other_middle) in &middles[at + 1..] {
                if middle.distance(*other_middle) < ONE_LAMP {
                    let (a, b) = (find(&mut parent, *root), find(&mut parent, *other));
                    parent[b] = a;
                }
            }
        }
    } else {
        let one_sq = ONE_LAMP * ONE_LAMP;
        let inv_one = 1.0 / ONE_LAMP;
        let mut grid_m: HashMap<[i32; 3], Vec<usize>> = HashMap::with_capacity(middles.len());
        for (idx, (_, middle)) in middles.iter().enumerate() {
            let key = (*middle * inv_one).floor().as_ivec3().to_array();
            grid_m.entry(key).or_default().push(idx);
        }
        for (&[x, y, z], list) in &grid_m {
            for (i, &idx_a) in list.iter().enumerate() {
                let (ra_idx, ma) = middles[idx_a];
                for &j in &list[i + 1..] {
                    let (rb_idx, mb) = middles[j];
                    if ma.distance_squared(mb) < one_sq {
                        let (a, b) = (find(&mut parent, ra_idx), find(&mut parent, rb_idx));
                        parent[b] = a;
                    }
                }
            }
            for [dx, dy, dz] in FORWARD_NEIGHBORS {
                let Some(others) = grid_m.get(&[x + dx, y + dy, z + dz]) else {
                    continue;
                };
                for &i in list {
                    let (ra_idx, ma) = middles[i];
                    for &j in others {
                        let (rb_idx, mb) = middles[j];
                        if ma.distance_squared(mb) < one_sq {
                            let (a, b) = (find(&mut parent, ra_idx), find(&mut parent, rb_idx));
                            parent[b] = a;
                        }
                    }
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..spots.len() {
        groups
            .entry(find(&mut parent, index))
            .or_default()
            .push(index);
    }
    let mut found: Vec<Found> = (groups.values())
        .map(|group| {
            let (mut area, mut centre, mut facing) = (0.0f32, Vec3::ZERO, Vec3::ZERO);
            let (mut colour, mut places) = (Vec3::ZERO, Vec::with_capacity(group.len()));
            for &index in group {
                let spot = &spots[index];
                area += spot.area;
                centre += spot.area * spot.at;
                facing += spot.area * spot.front;
                let chroma = spot.colour.max_element() - spot.colour.min_element();
                colour += spot.area * (chroma * chroma + 0.02) * spot.colour;
                places.push(spot.at);
            }
            let (centre, facing) = (centre / area, facing / area);
            let [lx, ly, lz, half] = longest(&places, centre);
            let way = Vec3::new(lx, ly, lz);
            Found {
                area,
                centre,
                facing,
                way,
                // The outermost places stand half a step inside the edge.
                half: half + 0.5 * step,
                thick: thickness(&places, centre, way) + step,
                colour: light_colour(colour),
            }
        })
        .collect();
    let largest = found.iter().map(|lamp| lamp.area).fold(0.0, f32::max);
    found.retain(|lamp| lamp.area >= SPECK * largest);
    found
}

/// Joins tubes that lie end to end (`JOIN_THICK`). Each join is the first
/// pair, in the order of `found`, that lies end to end. A pair already
/// found apart is looked at again only when a join changed one of its two
/// lamps.
fn join_tubes(found: &mut Vec<Found>) {
    // Half a tube is at least as long as thick, and no tube is thicker
    // than `TUBE_THICK`.
    let tube = |lamp: &Found| {
        lamp.thick > 0.0 && lamp.thick <= TUBE_THICK && 2.0 * lamp.half >= lamp.thick
    };
    let joined = |first: &Found, second: &Found| -> Option<(Vec3, f32)> {
        if !tube(first) || !tube(second) {
            return None;
        }
        let apart = second.centre - first.centre;
        let way = apart.try_normalize()?;
        let thick = first.thick.max(second.thick);
        let gap = apart.length() - first.half - second.half;
        (2.0 * (first.half + second.half) >= SLENDER * thick
            && way.dot(first.way).abs() >= 0.9
            && way.dot(second.way).abs() >= 0.9
            && gap >= -0.25 * thick
            && gap <= (JOIN_THICK * thick).min(JOIN_GAP))
        .then_some((way, apart.length()))
    };
    // Every pair whose first lamp comes before `from` was found apart,
    // unless one of its lamps is `changed`.
    let mut from = 0;
    let mut changed = vec![false; found.len()];
    loop {
        let changed_at: Vec<usize> = (0..found.len()).filter(|&at| changed[at]).collect();
        let mut pair = None;
        'search: for a in 0..found.len() {
            let again: &mut dyn Iterator<Item = usize> = if a >= from || changed[a] {
                &mut (a + 1..found.len())
            } else {
                &mut changed_at.iter().copied().filter(|&b| b > a)
            };
            for b in again {
                if let Some((way, apart)) = joined(&found[a], &found[b]) {
                    pair = Some((a, b, way, apart));
                    break 'search;
                }
            }
        }
        let Some((a, b, way, apart)) = pair else {
            return;
        };
        // Every pair before this one was found apart, so only the two lamps
        // this join changes need comparing again.
        let second = found.swap_remove(b);
        changed.truncate(found.len());
        changed.fill(false);
        changed[a] = true;
        if b < changed.len() {
            changed[b] = true;
        }
        from = a;
        let first = &mut found[a];
        let area = first.area + second.area;
        let half = 0.5 * (first.half + apart + second.half);
        first.centre += way * (half - first.half);
        first.facing = (first.facing * first.area + second.facing * second.area) / area;
        first.colour = (first.colour * first.area + second.colour * second.area) / area;
        first.thick = first.thick.max(second.thick);
        (first.area, first.way, first.half) = (area, way, half);
    }
}

/// The most pieces and the most lamps one glowing mesh gives. No stock mesh
/// comes near: the most is 725 lamps, on Dxun's `mg_ms1` in 421dxn. The cap
/// keeps a mod's mesh of many thousand glowing pieces from slowing an
/// area's load, as joining tubes compares lamps two by two.
const MOST_PER_MESH: usize = 2048;

/// Keeps the `most` items of `items` with the largest `area`, in their
/// order.
fn keep_largest<T>(items: &mut Vec<T>, most: usize, area: impl Fn(&T) -> f32) {
    if items.len() <= most {
        return;
    }
    let mut areas: Vec<f32> = items.iter().map(&area).collect();
    areas.sort_by(|a, b| b.total_cmp(a));
    let least = areas[most - 1];
    // Every item larger than the cut is kept. Of those equal to it, the
    // first ones are kept until there are `most`.
    let above = areas.iter().filter(|&&a| a > least).count();
    let mut ties = most - above;
    items.retain(|item| {
        let a = area(item);
        if a > least {
            return true;
        }
        let keep = a == least && ties > 0;
        ties -= usize::from(keep);
        keep
    });
}

/// The pieces and the lamps of a mesh, given its triangles' corners three
/// by three, and their texture coordinates and the texture where the mesh
/// has them.
///
/// Triangles that share a corner (to the millimetre) are one piece. The
/// pieces are as `Glow::parts` says, the largest first. Up to
/// `MOST_PER_MESH` pieces and lamps are kept, which is every one of a
/// stock mesh. Before 11 December 2026 only the 48 largest pieces and the
/// 96 largest lamps were, and a room that draws all its lamps with one mesh
/// lost its small ones: the 20 lamp posts of Nar Shaddaa's deck shed no
/// light.
///
/// The lamps are as `Glow::lamps` says. A piece whose texture is bright all
/// over, or hardly at all, is one lamp. In any other piece each bright
/// patch of the face is a lamp, at the middle of its bright texels and
/// facing as they do. The patches of one repeat of the texture are one
/// lamp, and so are patches nearer than `ONE_LAMP`: a panel of four tubes
/// is one lamp, and a band that repeats its texture has one lamp for each
/// repeat. Tubes cut in two by a clamp are joined. A lamp that faces
/// more up than out shines level.
///
/// With `follow` a long piece that bends, such as a strip along a curved
/// hall, is cut into lengths of `BEND_LENGTH` first, and each is a piece.
/// The game asks for that. The survey does not, so its numbers stay as
/// the owner approved them.
pub fn parts(
    corners: &[Vec3],
    uv: &[Vec2],
    texture: Option<&LampTexture>,
    follow: bool,
) -> (Vec<[f32; 11]>, Vec<[f32; 14]>) {
    let mut keys: HashMap<[i32; 3], usize> = HashMap::new();
    let mut parent: Vec<usize> = Vec::new();
    let mut of_corner = Vec::with_capacity(corners.len());
    for corner in corners {
        let key = (*corner * 1000.0).round().as_ivec3().to_array();
        let next = keys.len();
        let index = *keys.entry(key).or_insert(next);
        if index == parent.len() {
            parent.push(index);
        }
        of_corner.push(index);
    }
    for triangle in of_corner.as_chunks::<3>().0 {
        let root = find(&mut parent, triangle[0]);
        for &other in &triangle[1..] {
            let other = find(&mut parent, other);
            parent[other] = root;
        }
    }
    let textured = uv.len() == corners.len();
    let mut pieces: BTreeMap<usize, (Vec<Vec3>, Vec<Vec2>)> = BTreeMap::new();
    for (at, of) in of_corner.as_chunks::<3>().0.iter().enumerate() {
        let root = find(&mut parent, of[0]);
        let piece = pieces.entry(root).or_default();
        piece.0.extend_from_slice(&corners[3 * at..3 * at + 3]);
        if textured {
            piece.1.extend_from_slice(&uv[3 * at..3 * at + 3]);
        }
    }
    let mut found: Vec<Found> = Vec::new();
    let mut wholes: Vec<(f32, [f32; 11])> = Vec::new();
    let cut: Vec<(Vec<Vec3>, Vec<Vec2>)> = if follow {
        pieces
            .into_values()
            .flat_map(|(piece, uv)| lengths(piece, uv))
            .collect()
    } else {
        pieces.into_values().collect()
    };
    for (piece, uv) in &cut {
        let Some(mut lamp) = whole(piece) else {
            continue;
        };
        let [x, y, z, fx, fy, fz, width, lx, ly, lz, half, ..] = lamp.part();
        wholes.push((lamp.area, [x, y, z, fx, fy, fz, width, lx, ly, lz, half]));
        if let (Some(texture), true) = (texture, textured) {
            // A rough look first: most pieces are bright all over or dark.
            let (spots, _) = bright_spots(piece, uv, texture, ROUGH_SPOTS);
            let bright: f32 = spots.iter().map(|spot| spot.area).sum();
            if bright >= DIM * lamp.area && bright < WHOLE * lamp.area {
                let (spots, step) = bright_spots(piece, uv, texture, SPOTS);
                found.extend(patches(&spots, step));
                continue;
            }
            // Its colour is its bright texels', whatever its form.
            lamp.colour = light_colour(
                (spots.iter())
                    .map(|spot| {
                        let chroma = spot.colour.max_element() - spot.colour.min_element();
                        spot.area * (chroma * chroma + 0.02) * spot.colour
                    })
                    .sum(),
            );
        }
        found.push(lamp);
    }
    wholes.sort_by(|a, b| b.0.total_cmp(&a.0));
    wholes.truncate(MOST_PER_MESH);
    keep_largest(&mut found, MOST_PER_MESH, |lamp| lamp.area);
    join_tubes(&mut found);
    for lamp in &mut found {
        // A lamp set into a wall that faces more up than out, but not
        // straight up, shines level: a light held off it the way it faces
        // would stand in the lip of the wall above it.
        let level = Vec3::new(lamp.facing.x, lamp.facing.y, 0.0);
        let up = lamp.facing.z / lamp.facing.length().max(1e-6);
        if (TILTED_UP..STRAIGHT_UP).contains(&up) {
            lamp.facing = level.normalize_or_zero() * lamp.facing.length();
        }
    }
    found.sort_by(|a, b| b.area.total_cmp(&a.area));
    (
        wholes.into_iter().map(|(_, part)| part).collect(),
        found.iter().map(Found::part).collect(),
    )
}

/// A piece longer than this from its middle (metres) is looked at for a
/// bend. It bends when the middle of one of its lengths lies farther than
/// `BEND_OFF` metres from the straight line through the piece. Each length
/// is at most `BEND_LENGTH` metres.
const BEND_FROM: f32 = 3.0;
const BEND_OFF: f32 = 0.3;
const BEND_LENGTH: f32 = 3.0;

/// A welded piece cut into lengths where it is long and bends (`parts`,
/// `follow`). Any other piece comes back whole. A light stands on the
/// straight line through its lamp, and the straight line through a strip
/// that follows a curved hall leaves the hall. The Harbinger's curved hall
/// had lights 17 to 23 m long that lit odd wedges of its wall, which the
/// owner took for baked shadows (17 November 2026).
fn lengths(piece: Vec<Vec3>, uv: Vec<Vec2>) -> Vec<(Vec<Vec3>, Vec<Vec2>)> {
    let Some(lamp) = whole(&piece) else {
        return vec![(piece, uv)];
    };
    if !lamp.half.is_finite() || lamp.half <= BEND_FROM {
        return vec![(piece, uv)];
    }
    let raw_count = (2.0 * lamp.half / BEND_LENGTH).ceil();
    if !raw_count.is_finite() || raw_count <= 0.0 || raw_count > MOST_PER_MESH as f32 {
        return vec![(piece, uv)];
    }
    let count = raw_count as usize;
    let textured = uv.len() == piece.len();
    let mut cut: Vec<(Vec<Vec3>, Vec<Vec2>)> = vec![Default::default(); count];
    for (at, triangle) in piece.as_chunks::<3>().0.iter().enumerate() {
        let middle = (triangle[0] + triangle[1] + triangle[2]) / 3.0;
        let along = (middle - lamp.centre).dot(lamp.way);
        let bin = ((along + lamp.half) / (2.0 * lamp.half) * count as f32) as usize;
        let length = &mut cut[bin.min(count - 1)];
        length.0.extend_from_slice(triangle);
        if textured {
            length.1.extend_from_slice(&uv[3 * at..3 * at + 3]);
        }
    }
    cut.retain(|(corners, _)| !corners.is_empty());
    let bends = cut.iter().any(|(corners, _)| {
        let middle = corners.iter().sum::<Vec3>() / corners.len() as f32;
        let off = middle - lamp.centre;
        (off - lamp.way * off.dot(lamp.way)).length() > BEND_OFF
    });
    if bends { cut } else { vec![(piece, uv)] }
}

/// The way `corners` spread most about `centre` (a unit vector) and half
/// their length that way. The way is found by multiplying a guess by the
/// corners' spread a few times, which turns it to the longest axis.
pub fn longest(corners: &[Vec3], centre: Vec3) -> [f32; 4] {
    let mut way = Vec3::new(1.0, 0.7, 0.4).normalize();
    for _ in 0..12 {
        let turned: Vec3 = (corners.iter())
            .map(|corner| (*corner - centre) * (*corner - centre).dot(way))
            .sum();
        if turned.length_squared() < 1e-12 {
            return [0.0; 4];
        }
        way = turned.normalize();
    }
    let (least, most) = corners
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), corner| {
            let along = (*corner - centre).dot(way);
            (low.min(along), high.max(along))
        });
    if least > most {
        return [0.0; 4];
    }
    [way.x, way.y, way.z, 0.5 * (most - least)]
}

fn find(parent: &mut [usize], mut at: usize) -> usize {
    while parent[at] != at {
        parent[at] = parent[parent[at]];
        at = parent[at];
    }
    at
}

/// The fitted lights as the shader reads them (`odyssey_bindings.wesl`, `fitted`):
/// a grid over the area's floor plan, built once when the area loads. Each
/// cell lists the lights that reach it, so a surface reads only the lights
/// near it, every light of the area is always lit, and nothing depends on
/// where the camera is.
///
/// The grid's buffer is made when the first area with fitted lights
/// spawns (`fill_grid`), and kept at its size for the rest of the run.
/// Until then the materials bind `NO_GRID` (`grid_handle`).
pub const GRID: bevy::asset::Handle<bevy::render::storage::ShaderBuffer> =
    bevy::asset::uuid_handle!("7b1e4c92-3a6d-4f58-9c07-d2e5a8f1b634");
/// The grid with no light, one `vec4<u32>` of zeros, which the materials
/// bind until an area has fitted lights. A player who never sees fitted
/// lights holds 16 bytes for them in place of the 8 MB of `GRID`.
pub const NO_GRID: bevy::asset::Handle<bevy::render::storage::ShaderBuffer> =
    bevy::asset::uuid_handle!("4ead95fc-2172-45fe-850e-c18e0992c9fb");
/// Whether `GRID` is made (`fill_grid`).
static GRID_MADE: AtomicBool = AtomicBool::new(false);
/// How many 32-bit words the grid's buffer holds. `odyssey_bindings.wesl`'s
/// `fitted` is a quarter as many `vec4<u32>`.
pub const GRID_WORDS: usize = 1 << 21;
/// Where the rooms' links start (words), after the two heads: four words
/// for each of `VIS_ROOMS` rooms. Then the cells start.
const LINKS_AT: usize = 8;
/// Where each room's set `b` direct-light receiving scale starts (words),
/// one `f32` per room (`VIS_ROOMS` words = 32 `vec4`), followed by the cells.
const SCALES_AT: usize = LINKS_AT + 4 * kjk_game::lights::VIS_ROOMS;
const CELLS_AT: usize = SCALES_AT + kjk_game::lights::VIS_ROOMS;
/// How many words a light takes in a cell's list: two `vec4`.
const ENTRY_WORDS: usize = 8;
/// The strongest colour a list can hold. A channel has 10 bits.
const COLOUR_MOST: f32 = 4.0;

/// The range a light of colour `brightest` (its brightest channel) is packed
/// in: its colour runs up to `COLOUR_MOST` times 4 to this power, from 0 to
/// 2 (up to 4, 16 or 64). A brighter light is held at 64: a placed light of
/// 70 lit the frame's half floats past their most a few metres from it, and
/// the bloom spread that over the whole picture, which showed black. The shaders read it from the colour word's
/// two top bits. Before it, every light was held at `COLOUR_MOST`, so a
/// placed light of a remaster's light file brighter than 4 lit no more than
/// one of 4. 402dxn's light on the fern bank's bamboo was 6.15 in round 5
/// and 70 in round 7 of the ground plan's step 1, and neither lit more than
/// 4 would (2026-12-18).
fn colour_range(brightest: f32) -> u32 {
    (0..2)
        .find(|range| brightest <= COLOUR_MOST * (1u32 << (2 * range)) as f32)
        .unwrap_or(2)
}
/// The smallest cell (metres) and the most cells along one side.
const CELL: f32 = 1.0;
const CELLS_ACROSS: usize = 256;
/// The most lights one cell lists: its count has 12 bits.
const CELL_LIGHTS: usize = 4095;
/// A light's room where it is in none, and so reaches every room.
const NO_ROOM: u32 = 255;
/// A light is left out of a cell where it gives less than this
/// (`odyssey_bindings.wesl`, `FAINT`).
const FAINT: f32 = 0.002;

/// A fitted light as the grid holds it, in Bevy world space
/// (`kjk_game::lights::GpuLight`'s fields of the same names).
#[derive(Clone, Copy)]
pub struct GridLight {
    pub position_radius: bevy::math::Vec4,
    pub colour: Vec3,
    pub way: bevy::math::Vec4,
    pub aim: bevy::math::Vec4,
    /// The room it is in, which decides the rooms it reaches.
    pub room: Option<usize>,
    /// How much it lights the air (`Light::air`).
    pub air: f32,
    /// Whether its colour may pass `COLOUR_MOST` (`Light::bright`).
    pub bright: bool,
}

/// The grid with no light in it (`grid`).
fn no_grid() -> Vec<u8> {
    vec![0; CELLS_AT * 4]
}

/// `NO_GRID`'s buffer: the grid's heads read as no light.
pub fn empty_grid() -> Vec<u8> {
    vec![0; 16]
}

/// The grid a material binds when it is prepared: `GRID` once it is made,
/// else `NO_GRID`.
///
/// A material keeps the buffer it was prepared with. Bevy prepares a
/// material's bind group once, and does not prepare it again when a buffer
/// it binds is made anew at another size. So `GRID` is never resized, and
/// a material made before `GRID` binds `NO_GRID` and shows no fitted light
/// until it is made again. Every area's scene makes its materials anew as
/// it spawns, after `fill_grid`. A material prepared in the frame that
/// makes `GRID`, before its buffer is on the card, is prepared again in the
/// next frame.
pub fn grid_handle() -> bevy::asset::Handle<bevy::render::storage::ShaderBuffer> {
    if GRID_MADE.load(Ordering::Relaxed) {
        GRID
    } else {
        NO_GRID
    }
}

/// Prebuilt fitted-lights GPU grid buffer and colocated volumetric light list.
#[derive(Clone)]
pub struct Prebuilt {
    pub grid: Vec<u8>,
    pub placed: Vec<GridLight>,
}

/// Builds `(grid, placed)` for `fitted` using `fight`'s room links.
pub(crate) fn prebuild_from_lights(
    loaded: &LoadedScene,
    fight: &kjk_game::fight_rooms::FightRooms,
    fitted: &[Light],
) -> Prebuilt {
    let to_bevy = kjk_game::scene::game_to_bevy();
    let placed: Vec<GridLight> = (fitted.iter())
        .map(|light| GridLight {
            position_radius: (to_bevy * light.at).extend(light.radius),
            colour: light.colour,
            way: (to_bevy * light.way).normalize_or_zero().extend(light.half),
            aim: (to_bevy * light.aim).normalize_or_zero().extend(light.cone),
            room: fight.room_of(&loaded.rooms, light.at),
            air: light.air,
            bright: light.bright,
        })
        .collect();
    let rooms = loaded.rooms.len().min(kjk_game::lights::VIS_ROOMS);
    let linked: Vec<bevy::math::UVec4> = (0..rooms)
        .map(|room| {
            let mut bits = [0u32; 4];
            for from in 0..rooms {
                let unseen = fight.unseen(from).to_array();
                if unseen[room / 32] & (1 << (room % 32)) == 0 {
                    bits[from / 32] |= 1 << (from % 32);
                }
            }
            bevy::math::UVec4::from_array(bits)
        })
        .collect();
    let scales = room_direct_scales(loaded, fitted);
    Prebuilt {
        grid: grid(&placed, &linked, &scales),
        placed,
    }
}

/// Computes each room's receiving direct-light linear scale (`0.5..=6.0`),
/// matching Enhanced Lightmaps set `b` (`detail_bake/gpu.rs::room_levels`).
///
/// Baked areas with `probes-hybrid.bin` already carry each room's exact
/// `RoomLevels::scale` in `Probe::direct_scale`. Rooms without hybrid probes
/// (unbaked areas or rescued rooms) fall back to the same unshadowed set `b`
/// formula (`B_MEAN = 0.484`).
fn room_direct_scales(loaded: &LoadedScene, fitted: &[Light]) -> Vec<f32> {
    const B_MEAN: f32 = 0.484;
    const B_KNEE: f32 = 0.8;
    const B_OVER: f32 = 0.45;
    const B_LEAST: f32 = 0.5;
    const B_MOST: f32 = 6.0;
    const AVG_VIS: f32 = 0.55;

    let stored_level = |lin: f32| -> f32 {
        let s = lin.max(0.0).powf(1.0 / 2.2);
        if s <= B_KNEE {
            s
        } else {
            B_KNEE + B_OVER * (1.0 - (-(s - B_KNEE) / B_OVER).exp())
        }
    };

    let room_count = loaded.rooms.len().min(kjk_game::lights::VIS_ROOMS);
    let mut scales = vec![1.0f32; room_count];
    let mut from_probes = vec![false; room_count];

    for (room, rp) in loaded.probes.rooms.iter().enumerate().take(room_count) {
        if rp.hybrid && !rp.probes.is_empty() {
            let mut vals: Vec<f32> = rp
                .probes
                .iter()
                .map(|p| p.direct_scale)
                .filter(|s| s.is_finite() && *s > 0.0)
                .collect();
            if !vals.is_empty() {
                vals.sort_by(f32::total_cmp);
                scales[room] = vals[vals.len() / 2].clamp(B_LEAST, B_MOST);
                from_probes[room] = true;
            }
        }
    }

    let needs_fallback = from_probes.iter().any(|&ok| !ok);
    if needs_fallback && !fitted.is_empty() && !rules::task_budget::is_cancelled() {
        let mut room_samples: Vec<Vec<(f32, f32)>> = vec![Vec::new(); room_count];
        let mut area_w = 0.0f32;
        let mut area_stored = 0.0f32;
        for (room, view) in loaded.rooms.iter().enumerate().take(room_count) {
            if rules::task_budget::is_cancelled() {
                return scales;
            }
            let Some(model) = view.model else {
                continue;
            };
            let placed = &loaded.models[model];
            let frame = placement(placed);
            let total_tris: usize = placed
                .ir
                .meshes
                .iter()
                .filter(|mesh| {
                    mesh.lightmap.is_some() && !mesh.positions.is_empty() && mesh.indices.len() >= 3
                })
                .map(|mesh| mesh.indices.len() / 3)
                .sum();
            let tri_stride = if total_tris > LEVEL_MAX_ROOM_TRIS {
                total_tris.div_ceil(LEVEL_MAX_ROOM_TRIS)
            } else {
                1
            };
            let tri_weight = tri_stride as f32;
            let mut tri_idx = 0usize;
            for mesh in (placed.ir.meshes.iter()).filter(|mesh| mesh.lightmap.is_some()) {
                if rules::task_budget::is_cancelled() {
                    return scales;
                }
                if mesh.positions.is_empty() || mesh.indices.len() < 3 {
                    continue;
                }
                let node = frame * to_mat4(&placed.ir.nodes[mesh.node].world);
                let mut mesh_low = Vec3::splat(f32::INFINITY);
                let mut mesh_high = Vec3::splat(f32::NEG_INFINITY);
                for pos in &mesh.positions {
                    let p = node.transform_point3(Vec3::from_array(*pos));
                    if p.is_finite() {
                        mesh_low = mesh_low.min(p);
                        mesh_high = mesh_high.max(p);
                    }
                }
                if !mesh_low.is_finite() || !mesh_high.is_finite() {
                    continue;
                }
                let mesh_lights: Vec<(&Light, f32)> = fitted
                    .iter()
                    .filter_map(|light| {
                        if !light.at.is_finite()
                            || !light.radius.is_finite()
                            || !light.half.is_finite()
                            || light.radius <= 0.0
                            || light.half < 0.0
                        {
                            return None;
                        }
                        let reach = light.radius + light.half;
                        let reach_sq = reach * reach;
                        (reach_sq.is_finite()
                            && light_hits_aabb(light, reach_sq, mesh_low, mesh_high))
                        .then_some((light, reach_sq))
                    })
                    .collect();
                for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                    let cur = tri_idx;
                    tri_idx += 1;
                    if !cur.is_multiple_of(tri_stride) {
                        continue;
                    }
                    let (Some(pa), Some(pb), Some(pc)) = (
                        mesh.positions.get(a as usize),
                        mesh.positions.get(b as usize),
                        mesh.positions.get(c as usize),
                    ) else {
                        continue;
                    };
                    let wa = node.transform_point3(Vec3::from_array(*pa));
                    let wb = node.transform_point3(Vec3::from_array(*pb));
                    let wc = node.transform_point3(Vec3::from_array(*pc));
                    if !wa.is_finite() || !wb.is_finite() || !wc.is_finite() {
                        continue;
                    }
                    let size = 0.5 * (wb - wa).cross(wc - wa).length();
                    if !size.is_finite() || size <= 1e-6 {
                        continue;
                    }
                    let middle = (wa + wb + wc) / 3.0;
                    let normal = (mesh.normals.get(a as usize))
                        .zip(mesh.normals.get(b as usize))
                        .zip(mesh.normals.get(c as usize))
                        .and_then(|((na, nb), nc)| {
                            let n = Vec3::from_array(*na)
                                + Vec3::from_array(*nb)
                                + Vec3::from_array(*nc);
                            node.transform_vector3(n).try_normalize()
                        });
                    let mut given = 0.0f32;
                    for &(light, reach_sq) in &mesh_lights {
                        if light.at.distance_squared(middle) < reach_sq {
                            given += gives(light, middle, normal);
                        }
                    }
                    let w_size = size * tri_weight;
                    room_samples[room].push((w_size, given));
                    area_w += w_size;
                    area_stored += w_size * stored_level(given);
                }
            }
        }
        let area_mean = if area_w > 0.0 {
            area_stored / area_w
        } else {
            0.0
        };
        if area_mean > 1e-4 {
            let factor = B_MEAN / area_mean;
            for room in 0..room_count {
                if from_probes[room] || room_samples[room].is_empty() {
                    continue;
                }
                let w_sum: f32 = room_samples[room].iter().map(|(w, _)| *w).sum();
                if w_sum <= 1e-6 {
                    continue;
                }
                let unshadowed_mean = room_samples[room]
                    .iter()
                    .map(|(w, g)| w * stored_level(*g))
                    .sum::<f32>()
                    / w_sum;
                if unshadowed_mean <= 1e-4 {
                    continue;
                }
                let target = unshadowed_mean * factor;
                let mean_at = |k: f32| -> f32 {
                    room_samples[room]
                        .iter()
                        .map(|(w, g)| w * stored_level(g * AVG_VIS * k))
                        .sum::<f32>()
                        / w_sum
                };
                let scale = if mean_at(B_MOST) <= target {
                    B_MOST
                } else if mean_at(B_LEAST) >= target {
                    B_LEAST
                } else {
                    let (mut low, mut high) = (B_LEAST, B_MOST);
                    for _ in 0..20 {
                        let mid = 0.5 * (low + high);
                        if mean_at(mid) < target {
                            low = mid;
                        } else {
                            high = mid;
                        }
                    }
                    0.5 * (low + high)
                };
                scales[room] = scale;
            }
        }
    }

    if !scales.is_empty() {
        let min_s = scales.iter().copied().fold(f32::INFINITY, f32::min);
        let max_s = scales.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let hybrid_n = from_probes.iter().filter(|&&b| b).count();
        bevy::log::info!(
            "fitted lights: room direct scales ({hybrid_n}/{} from probes): min={min_s:.2} max={max_s:.2}",
            scales.len()
        );
    }
    scales
}

/// v7: a light's colour word holds its range in the top two bits
/// (`colour_range`), so a grid of v5 would show its bright lights at 4, and
/// each placed light keeps `GridLight::bright`.
const GRID_CACHE_FORMAT: &str = "fitted-lights-v7";
/// The bytes of one placed light in the grid's cache.
const PLACED_BYTES: usize = 72;

fn encode_prebuilt(prebuilt: &Prebuilt) -> Vec<u8> {
    let used = prebuilt
        .grid
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |i| i + 1);
    let mut out = Vec::with_capacity(4 + prebuilt.placed.len() * PLACED_BYTES + used);
    out.extend_from_slice(&(prebuilt.placed.len() as u32).to_le_bytes());
    let push_vec4 = |buf: &mut Vec<u8>, v: bevy::math::Vec4| {
        for f in v.to_array() {
            buf.extend_from_slice(&f.to_le_bytes());
        }
    };
    for light in &prebuilt.placed {
        push_vec4(&mut out, light.position_radius);
        for f in light.colour.to_array() {
            out.extend_from_slice(&f.to_le_bytes());
        }
        push_vec4(&mut out, light.way);
        push_vec4(&mut out, light.aim);
        out.extend_from_slice(&light.room.map_or(u32::MAX, |r| r as u32).to_le_bytes());
        out.extend_from_slice(&light.air.to_le_bytes());
        out.extend_from_slice(&u32::from(light.bright).to_le_bytes());
    }
    out.extend_from_slice(&prebuilt.grid[..used]);
    out
}

fn decode_prebuilt(bytes: &[u8]) -> Option<Prebuilt> {
    if bytes.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes(bytes[0..4].try_into().ok()?) as usize;
    let placed_bytes = count.checked_mul(PLACED_BYTES)?;
    let body_end = 4usize.checked_add(placed_bytes)?;
    if bytes.len() < body_end || bytes.len() - body_end > GRID_WORDS * 4 {
        return None;
    }
    let read_f32 = |chunk: &[u8], off: usize| -> Option<f32> {
        Some(f32::from_le_bytes(
            chunk.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    let mut placed = Vec::with_capacity(count);
    for i in 0..count {
        let c = &bytes[4 + i * PLACED_BYTES..4 + (i + 1) * PLACED_BYTES];
        let position_radius = bevy::math::Vec4::new(
            read_f32(c, 0)?,
            read_f32(c, 4)?,
            read_f32(c, 8)?,
            read_f32(c, 12)?,
        );
        let colour = Vec3::new(read_f32(c, 16)?, read_f32(c, 20)?, read_f32(c, 24)?);
        let way = bevy::math::Vec4::new(
            read_f32(c, 28)?,
            read_f32(c, 32)?,
            read_f32(c, 36)?,
            read_f32(c, 40)?,
        );
        let aim = bevy::math::Vec4::new(
            read_f32(c, 44)?,
            read_f32(c, 48)?,
            read_f32(c, 52)?,
            read_f32(c, 56)?,
        );
        let raw_room = u32::from_le_bytes(c[60..64].try_into().ok()?);
        let room = (raw_room != u32::MAX).then_some(raw_room as usize);
        placed.push(GridLight {
            position_radius,
            colour,
            way,
            aim,
            room,
            air: read_f32(c, 64)?,
            bright: c[68] != 0,
        });
    }
    // The zeros at the grid's end are not stored. A grid is whole `vec4`, and
    // the last one of a light holds its radius, which is never 0.
    let mut grid = bytes[body_end..].to_vec();
    let whole = grid.len().next_multiple_of(16).max(CELLS_AT * 4);
    grid.resize(whole, 0);
    Some(Prebuilt { grid, placed })
}

/// What a scene's fitted lights are read from besides the scene itself
/// (`lights`). The key of the grid kept on disk (`grid_key`) covers each
/// of them.
#[derive(Clone, Debug, Default)]
pub struct LightInputs {
    /// The texts of the light data's `k1.toml`, `tsl.toml` and
    /// `fittings.toml` built into the program, which `kinds` and `fittings`
    /// read.
    pub data: [&'static str; 3],
    /// Digest of merged `lighting/kinds.toml` overrides from active mods, if any.
    pub own_kinds: Option<[u8; 32]>,
    /// Digest of this module's lighting data (`own_lights`, `lights`, `lamps`,
    /// `sun`) from active mods, if any. Quests, scripts, boxes, props, panels,
    /// links, and effects are excluded so non-lighting edits do not invalidate
    /// the fitted-lights grid cache.
    pub level: Option<[u8; 32]>,
}

impl LightInputs {
    /// The inputs of a scene with no active mod level data.
    pub fn of_run() -> LightInputs {
        LightInputs {
            data: [TABLES[0], TABLES[1], FITTINGS],
            own_kinds: None,
            level: None,
        }
    }

    /// The inputs of `module`'s scene using `level_data`.
    pub fn of(module: &str, level_data: &kjk_game::level_data::LevelData) -> LightInputs {
        LightInputs {
            data: [TABLES[0], TABLES[1], FITTINGS],
            own_kinds: level_data.kinds_digest(),
            level: level_data.area_lighting_digest(module),
        }
    }
}

/// The key of `loaded`'s grid of fitted lights in the store, for the game
/// `game_key`. It covers the scene's rooms, doors, placeables and lamps, with
/// their models and textures, the modes that choose whether the lights
/// shine, and `inputs`. A scene whose lights would differ has another key,
/// so a light data file changed does not leave the old lights in the
/// cache.
pub fn grid_key(loaded: &LoadedScene, game_key: &str, inputs: &LightInputs) -> store::Key {
    let mut hasher = blake3::Hasher::new();
    let hash_str = |h: &mut blake3::Hasher, s: &str| {
        h.update(&(s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    let hash_f32s = |h: &mut blake3::Hasher, vals: &[f32]| {
        h.update(&(vals.len() as u64).to_le_bytes());
        for &v in vals {
            h.update(&v.to_le_bytes());
        }
    };
    hash_str(&mut hasher, GRID_CACHE_FORMAT);
    hash_str(&mut hasher, game_key);
    hash_str(&mut hasher, &loaded.name.to_ascii_lowercase());
    hasher.update(&[
        u8::from(loaded.lit),
        u8::from(loaded.baked),
        loaded.lighting_mode.trial() as u8,
        u8::from(wanted_in_mode(loaded.lighting_mode)),
        u8::from(wanted_in_rt_mode(loaded.lighting_mode, loaded.baked)),
    ]);
    hash_str(&mut hasher, variable().unwrap_or(""));
    for text in &inputs.data {
        hash_str(&mut hasher, text);
    }
    hasher.update(&[u8::from(inputs.own_kinds.is_some())]);
    if let Some(own_kinds) = &inputs.own_kinds {
        hasher.update(own_kinds);
    }
    hasher.update(&[u8::from(inputs.level.is_some())]);
    if let Some(level) = &inputs.level {
        hasher.update(level);
    }
    hash_str(&mut hasher, loaded.area_data.light_file().unwrap_or(""));

    hasher.update(&(loaded.rooms.len() as u64).to_le_bytes());
    for room in &loaded.rooms {
        hash_str(&mut hasher, &room.name.to_ascii_lowercase());
        hasher.update(&(room.model.unwrap_or(usize::MAX) as u64).to_le_bytes());
        hasher.update(&(room.visible.len() as u64).to_le_bytes());
        for vis in &room.visible {
            hash_str(&mut hasher, &vis.to_ascii_lowercase());
        }
        hasher.update(&(room.floor.len() as u64).to_le_bytes());
        for tri in &room.floor {
            for pt in tri {
                hash_f32s(&mut hasher, pt);
            }
        }
    }
    hasher.update(&(loaded.doors.len() as u64).to_le_bytes());
    for door in &loaded.doors {
        hasher.update(&(door.model as u64).to_le_bytes());
    }
    hasher.update(&(loaded.instance_models.len() as u64).to_le_bytes());
    for (&obj, &model) in &loaded.instance_models {
        hasher.update(&obj.to_le_bytes());
        hasher.update(&(model as u64).to_le_bytes());
    }
    hasher.update(&(loaded.lamps.len() as u64).to_le_bytes());
    for &(model, on) in &loaded.lamps {
        hasher.update(&(model.unwrap_or(usize::MAX) as u64).to_le_bytes());
        hasher.update(&[u8::from(on)]);
    }

    let mut relevant: BTreeSet<usize> = loaded.rooms.iter().filter_map(|r| r.model).collect();
    relevant.extend(loaded.doors.iter().map(|d| d.model));
    relevant.extend(loaded.instance_models.values().copied());
    relevant.extend(loaded.lamps.iter().filter_map(|(model, _)| *model));
    let mut tex_names: BTreeSet<&str> = BTreeSet::new();
    for idx in relevant {
        let Some(placed) = loaded.models.get(idx) else {
            continue;
        };
        hasher.update(&(idx as u64).to_le_bytes());
        hash_str(&mut hasher, &placed.ir.name.to_ascii_lowercase());
        hash_f32s(&mut hasher, &placed.offset);
        hasher.update(&placed.facing.to_le_bytes());
        // The model's attachment, which `placement` applies.
        hasher.update(&[u8::from(placed.attach.is_some())]);
        for row in placed.attach.iter().flatten() {
            hash_f32s(&mut hasher, row);
        }
        hasher.update(&(placed.ir.lights.len() as u64).to_le_bytes());
        for light in &placed.ir.lights {
            hasher.update(&light.color[0].to_le_bytes());
            hasher.update(&light.color[1].to_le_bytes());
            hasher.update(&light.color[2].to_le_bytes());
            hasher.update(&light.multiplier.to_le_bytes());
            hasher.update(&light.radius.to_le_bytes());
            hasher.update(&[u8::from(light.ambient_only)]);
            if let Some(node) = placed.ir.nodes.get(light.node) {
                for row in &node.world {
                    hash_f32s(&mut hasher, row);
                }
            }
        }
        hasher.update(&(placed.ir.meshes.len() as u64).to_le_bytes());
        for mesh in &placed.ir.meshes {
            hash_str(&mut hasher, mesh.texture.as_deref().unwrap_or(""));
            hash_str(&mut hasher, mesh.lightmap.as_deref().unwrap_or(""));
            if let Some(name) = mesh.texture.as_deref() {
                tex_names.insert(name);
            }
            if let Some(name) = mesh.lightmap.as_deref() {
                tex_names.insert(name);
            }
            hash_f32s(&mut hasher, &mesh.self_illum);
            if let Some(node) = placed.ir.nodes.get(mesh.node) {
                for row in &node.world {
                    hash_f32s(&mut hasher, row);
                }
            }
            hasher.update(&(mesh.positions.len() as u64).to_le_bytes());
            for p in &mesh.positions {
                hash_f32s(&mut hasher, p);
            }
            hasher.update(&(mesh.normals.len() as u64).to_le_bytes());
            for n in &mesh.normals {
                hash_f32s(&mut hasher, n);
            }
            hasher.update(&(mesh.uv1.len() as u64).to_le_bytes());
            for uv in &mesh.uv1 {
                hash_f32s(&mut hasher, uv);
            }
            hasher.update(&(mesh.uv2.len() as u64).to_le_bytes());
            for uv in &mesh.uv2 {
                hash_f32s(&mut hasher, uv);
            }
            hasher.update(&(mesh.indices.len() as u64).to_le_bytes());
            for &i in &mesh.indices {
                hasher.update(&i.to_le_bytes());
            }
        }
    }

    let hash_tex = |h: &mut blake3::Hasher, name: &str, tex: &TextureIr| {
        hash_str(h, name);
        h.update(&tex.width.to_le_bytes());
        h.update(&tex.height.to_le_bytes());
        let enc = match tex.encoding {
            Encoding::Rgba8 => 0u8,
            Encoding::Bc1 => 1,
            Encoding::Bc1Holes => 2,
            Encoding::Bc3 => 3,
            Encoding::Rgba16Float => 4,
        };
        h.update(&[enc]);
        h.update(&(tex.mips.len() as u64).to_le_bytes());
        for mip in &tex.mips {
            h.update(&(mip.len() as u64).to_le_bytes());
            h.update(mip);
        }
    };

    hasher.update(&(tex_names.len() as u64).to_le_bytes());
    for name in tex_names {
        if let Some(tex) = loaded.textures.get(name) {
            hash_tex(&mut hasher, name, tex);
        }
    }
    hasher.update(&(loaded.stored_lightmaps.len() as u64).to_le_bytes());
    for (name, tex) in &loaded.stored_lightmaps {
        hash_tex(&mut hasher, name, tex);
    }
    hasher.update(&(loaded.probes.rooms.len() as u64).to_le_bytes());
    for rp in &loaded.probes.rooms {
        hasher.update(&[u8::from(rp.hybrid)]);
        if rp.hybrid && !rp.probes.is_empty() {
            let mut vals: Vec<f32> = rp
                .probes
                .iter()
                .map(|p| p.direct_scale)
                .filter(|s| s.is_finite() && *s > 0.0)
                .collect();
            if !vals.is_empty() {
                vals.sort_by(f32::total_cmp);
                hasher.update(&vals[vals.len() / 2].to_bits().to_le_bytes());
            }
        }
    }

    let digest = hasher.finalize();
    store::Key::of(GRID_CACHE_FORMAT, &[digest.as_bytes()])
}

/// The fitted lights' builder, run while an area loads (`area_builds`):
/// when the area's lighting mode draws them, and unless `KJK_FITTED_DUMP`
/// asks for them to be made on the main thread.
pub const AREA_BUILDER: kjk_game::area_builds::AreaBuilder = kjk_game::area_builds::AreaBuilder {
    name: "fitted lights",
    after: &[],
    build: |scene, game| {
        (wanted_in_rt_mode(scene.lighting_mode, scene.baked)
            && std::env::var_os("KJK_FITTED_DUMP").is_none())
        .then(|| std::sync::Arc::new(build_for_scene(scene, game.key())) as _)
    },
};

/// Computes (or loads from `store`) the fitted lights GPU grid buffer and
/// colocated volumetric lights off the main thread.
pub fn build_for_scene(loaded: &LoadedScene, game_key: &str) -> Prebuilt {
    let kind = format!("bake/{game_key}/{GRID_CACHE_FORMAT}");
    let cached = store::Store::open().map(|store| {
        let inputs = LightInputs::of(module_of(&loaded.name), &loaded.level_data);
        (store, grid_key(loaded, game_key, &inputs))
    });
    if let Some((store, key)) = &cached
        && let Some(compressed) = store.get(&kind, key)
        && let Ok(bytes) = lz4_flex::decompress_size_prepended(&compressed)
        && let Some(prebuilt) = decode_prebuilt(&bytes)
    {
        return prebuilt;
    }

    let fitted = if loaded.lit {
        lights(loaded)
    } else {
        Vec::new()
    };
    if rules::task_budget::is_cancelled() {
        return Prebuilt {
            grid: no_grid(),
            placed: Vec::new(),
        };
    }
    bevy::log::info!("KJK_FITTED_LIGHTS: {} lights", fitted.len());
    let bounds = kjk_game::scene::room_bounds(loaded);
    let fight = kjk_game::fight_rooms::FightRooms::new(&loaded.rooms, &bounds);
    let prebuilt = prebuild_from_lights(loaded, &fight, &fitted);

    if !rules::task_budget::is_tainted_or_cancelled()
        && let Some((store, key)) = &cached
    {
        let raw = encode_prebuilt(&prebuilt);
        let compressed = lz4_flex::compress_prepend_size(&raw);
        let _ = store.put(&kind, key, &compressed);
    }
    prebuilt
}

/// The 32-bit word at `word` of `bytes`.
fn word_of(bytes: &[u8], word: usize) -> u32 {
    let at = word * 4;
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The words of `grid` that the cells' lists take. `None` when it has no light.
fn lists_of(grid: &[u8]) -> Option<std::ops::Range<usize>> {
    let words = grid.len() / 4;
    if words <= CELLS_AT {
        return None;
    }
    let cells = word_of(grid, 0) as usize * word_of(grid, 1) as usize;
    let start = word_of(grid, 2) as usize * 4;
    if cells == 0 || start >= words || CELLS_AT + cells > words {
        return None;
    }
    let entries = (CELLS_AT..CELLS_AT + cells)
        .map(|cell| word_of(grid, cell))
        .filter(|listed| listed & 0xfff != 0)
        .map(|listed| ((listed >> 12) + (listed & 0xfff)) as usize)
        .max()
        .unwrap_or(0);
    Some(start..(start + ENTRY_WORDS * entries).min(words))
}

/// Moves the lights and the cells of `grid` by `offset_bevy`, so that the
/// shaders read them in the shifted render space. A shader that adds the
/// render origin to a place far away loses precision.
fn shift_grid_bytes(grid: &mut [u8], offset_bevy: Vec3) {
    let Some(lists) = lists_of(grid) else {
        return;
    };
    let mut add = |word: usize, by: f32| {
        let moved = f32::from_bits(word_of(grid, word)) + by;
        grid[word * 4..word * 4 + 4].copy_from_slice(&moved.to_le_bytes());
    };
    add(4, offset_bevy.x);
    add(5, offset_bevy.z);
    for entry in lists.step_by(ENTRY_WORDS) {
        for (axis, by) in offset_bevy.to_array().into_iter().enumerate() {
            add(entry + axis, by);
        }
    }
}

/// Moves the lights that `GRID` holds by `offset_bevy`.
pub(crate) fn shift_grid(buffers: &mut Assets<ShaderBuffer>, offset_bevy: Vec3) {
    let has_lights = (buffers.get(&GRID))
        .and_then(kjk_game::shader_data::bytes)
        .is_some_and(|grid| lists_of(grid).is_some());
    if has_lights
        && let Some(mut buffer) = buffers.get_mut(&GRID)
        && let Some(grid) = kjk_game::shader_data::bytes_mut(&mut buffer)
    {
        shift_grid_bytes(grid, offset_bevy);
    }
}

/// Puts `grid` (`grid`), moved by `offset_bevy`, in `GRID`, and makes `GRID`
/// the first time. The buffer on the card always has `GRID_WORDS`. Its words
/// after the end of `grid` can be those of an earlier grid, because no cell
/// refers to them.
pub(crate) fn fill_grid(buffers: &mut Assets<ShaderBuffer>, mut grid: Vec<u8>, offset_bevy: Vec3) {
    shift_grid_bytes(&mut grid, offset_bevy);
    let usages = bevy::asset::RenderAssetUsages::default();
    let mut buffer = ShaderBuffer::new(grid, usages);
    buffer.resize_buffer(GRID_WORDS as u64 * 4);
    let _ = buffers.insert(&GRID, buffer);
    GRID_MADE.store(true, Ordering::Relaxed);
}

/// Takes the lights out of `GRID`, when it is made.
pub(crate) fn clear_grid(buffers: &mut Assets<ShaderBuffer>) {
    if buffers.contains(&GRID) {
        fill_grid(buffers, no_grid(), Vec3::ZERO);
    }
}

/// How far from a light it still gives a surface `FAINT` or more.
fn shown_to(light: &GridLight) -> f32 {
    let radius = light.position_radius.w;
    let strongest = light.colour.max_element();
    (1..=32)
        .rev()
        .map(|step| radius * step as f32 / 32.0)
        .find(|distance| strongest * falloff(*distance * 31.0 / 32.0, radius) >= FAINT)
        .unwrap_or(0.0)
}

/// A direction as three signed bytes in the low bytes of a word, which
/// `odyssey.wesl` reads back with `unpack4x8snorm`.
fn bytes_of(way: Vec3) -> u32 {
    let byte = |v: f32| ((v.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8 as u32;
    let way = way.normalize_or_zero();
    byte(way.x) | (byte(way.y) << 8) | (byte(way.z) << 16)
}

/// The square of how far the line from `from` to `to` is from the
/// rectangle between `low` and `high`. It is 0 where they meet.
fn apart(from: Vec2, to: Vec2, low: Vec2, high: Vec2) -> f32 {
    // The part of the line inside the rectangle, if any.
    let along = to - from;
    let (mut enters, mut leaves) = (0.0f32, 1.0f32);
    for axis in 0..2 {
        if along[axis] == 0.0 {
            if from[axis] < low[axis] || from[axis] > high[axis] {
                enters = f32::MAX;
            }
            continue;
        }
        let one = (low[axis] - from[axis]) / along[axis];
        let other = (high[axis] - from[axis]) / along[axis];
        enters = enters.max(one.min(other));
        leaves = leaves.min(one.max(other));
    }
    if enters <= leaves {
        return 0.0;
    }
    // Apart, they are nearest at an end of the line or at a corner of the
    // rectangle.
    let to_rectangle = |point: Vec2| point.distance_squared(point.clamp(low, high));
    let to_line = |point: Vec2| {
        let share = ((point - from).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
        point.distance_squared(from + along * share)
    };
    [
        low,
        high,
        Vec2::new(low.x, high.y),
        Vec2::new(high.x, low.y),
    ]
    .into_iter()
    .map(to_line)
    .chain([to_rectangle(from), to_rectangle(to)])
    .fold(f32::MAX, f32::min)
}

/// The grid for `lights`, up to the end of its last list. `linked` has, for
/// each room, a bit for each room whose lights reach it. The grid holds, in
/// this order:
/// - two heads: how many columns and rows, where the lists start, the
///   grid's corner and one over a cell's width;
/// - the rooms' links;
/// - a word for each cell: where its list starts and how long it is;
/// - the cells' lists. A light in a list is two `vec4` side by side. The
///   first is its place and how far around it anything is lit. A surface
///   outside that reads no more of the light. The second is the rest,
///   packed: its colour (10 bits a channel, up to `COLOUR_MOST` times its
///   range, `colour_range`, in the top two bits), its
///   radius, the way a strip runs with its cone, and the way it shines
///   with its room.
///
/// A cell lists a light that shows anywhere over it. A strip shows
/// around its line, not around its middle, so it is left out of the cells
/// off its ends' sides.
///
/// A light is written into every list that holds it. A surface then
/// reads memory that lies together, which the graphics card does much
/// faster than reads all over a list of lights (measured on the Harbinger,
/// 17 November 2026).
///
/// A cell is `CELL` wide, or wider in an area too large for
/// `CELLS_ACROSS` of them or with too many lights for the buffer.
pub fn grid(lights: &[GridLight], linked: &[bevy::math::UVec4], room_scales: &[f32]) -> Vec<u8> {
    let mut words = vec![0u32; GRID_WORDS];
    for room in 0..kjk_game::lights::VIS_ROOMS {
        let scale = room_scales
            .get(room)
            .copied()
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(1.0);
        words[SCALES_AT + room] = scale.to_bits();
    }
    let bytes = |words: &[u32]| words.iter().flat_map(|word| word.to_le_bytes()).collect();
    // What each light covers of the floor plan (x and z): its place, how
    // far it shows with a strip's half length added, and from its place to
    // a strip's end.
    let covers: Vec<(Vec2, f32, Vec2)> = (lights.iter())
        .map(|light| {
            let at = Vec2::new(light.position_radius.x, light.position_radius.z);
            let way = light.way.truncate().normalize_or_zero();
            let shown = shown_to(light);
            let reach = if shown > 0.0 {
                shown + light.way.w
            } else {
                0.0
            };
            (at, reach, Vec2::new(way.x, way.z) * light.way.w)
        })
        .collect();
    let shown: Vec<usize> = (0..lights.len())
        .filter(|&index| {
            let (at, reach, end) = covers[index];
            let radius = lights[index].position_radius.w;
            at.is_finite()
                && reach.is_finite()
                && reach > 0.0
                && end.is_finite()
                && radius.is_finite()
                && radius > 0.0
                && lights[index].way.w.is_finite()
                && lights[index].way.w >= 0.0
        })
        .collect();
    if shown.is_empty() || rules::task_budget::is_cancelled() {
        return bytes(&words[..CELLS_AT]);
    }
    // Each light's two `vec4`.
    let packed: Vec<[u32; ENTRY_WORDS]> = (lights.iter())
        .map(|light| {
            let place = (light.position_radius.truncate())
                .extend(light.position_radius.w + light.way.w)
                .to_array()
                .map(f32::to_bits);
            // A remaster's placed light brighter than `COLOUR_MOST` takes a
            // wider range, written in the two top bits (`colour_range`).
            // Every other light is packed as before, bit for bit.
            let range = if light.bright {
                colour_range(light.colour.max_element())
            } else {
                0
            };
            let most = COLOUR_MOST * (1u32 << (2 * range)) as f32;
            let channel = |v: f32| ((v / most).clamp(0.0, 1.0) * 1023.0).round() as u32;
            let colour = channel(light.colour.x)
                | (channel(light.colour.y) << 10)
                | (channel(light.colour.z) << 20)
                | (range << 30);
            let cone = (light.aim.w.clamp(0.0, 1.0) * 127.0).round() as u32;
            let room = light
                .room
                .map_or(NO_ROOM, |room| (room as u32).min(NO_ROOM));
            [
                place[0],
                place[1],
                place[2],
                place[3],
                colour,
                light.position_radius.w.to_bits(),
                bytes_of(light.way.truncate()) | (cone << 24),
                bytes_of(light.aim.truncate()) | (room << 24),
            ]
        })
        .collect();
    let low = (shown.iter())
        .map(|index| covers[*index].0 - covers[*index].1)
        .fold(Vec2::MAX, Vec2::min);
    let high = (shown.iter())
        .map(|index| covers[*index].0 + covers[*index].1)
        .fold(Vec2::MIN, Vec2::max);
    let span = (high - low).max_element();
    if !low.is_finite() || !high.is_finite() || !span.is_finite() {
        return bytes(&words[..CELLS_AT]);
    }
    let mut cell = CELL.max(span / CELLS_ACROSS as f32);
    if !cell.is_finite() || cell <= 0.0 {
        return bytes(&words[..CELLS_AT]);
    }
    for _ in 0..32 {
        if rules::task_budget::is_cancelled() {
            return bytes(&words[..CELLS_AT]);
        }
        let columns = (((high.x - low.x) / cell).ceil().max(1.0) as usize).min(CELLS_ACROSS + 1);
        let rows = (((high.y - low.y) / cell).ceil().max(1.0) as usize).min(CELLS_ACROSS + 1);
        let Some(cell_count) = columns.checked_mul(rows) else {
            return no_grid();
        };
        if CELLS_AT.saturating_add(cell_count) > GRID_WORDS {
            cell *= 1.5;
            continue;
        }
        let mut lists: Vec<Vec<u32>> = vec![Vec::new(); cell_count];
        for &index in &shown {
            let (at, reach, end) = covers[index];
            let shows = reach - lights[index].way.w;
            let first = ((at - reach - low) / cell).floor().max(Vec2::ZERO);
            let last = ((at + reach - low) / cell).floor().max(Vec2::ZERO);
            let row_start = (first.y as usize).min(rows - 1);
            let row_end = (last.y as usize).min(rows - 1);
            let col_start = (first.x as usize).min(columns - 1);
            let col_end = (last.x as usize).min(columns - 1);
            for row in row_start..=row_end {
                for column in col_start..=col_end {
                    let corner = low + Vec2::new(column as f32, row as f32) * cell;
                    let list = &mut lists[row * columns + column];
                    if apart(at - end, at + end, corner, corner + cell) < shows * shows
                        && list.len() < CELL_LIGHTS
                    {
                        list.push(index as u32);
                    }
                }
            }
        }
        let listed: usize = lists.iter().map(Vec::len).sum();
        let lists_at = (CELLS_AT + cell_count).next_multiple_of(4);
        if lists_at + ENTRY_WORDS * listed > GRID_WORDS || listed >= 1 << 20 {
            if cell > 64.0 || !cell.is_finite() {
                bevy::log::warn!(
                    "fitted lights: {} lights are too many for the grid",
                    lights.len()
                );
                return no_grid();
            }
            cell *= 1.5;
            continue;
        }
        words[0] = columns as u32;
        words[1] = rows as u32;
        words[2] = (lists_at / 4) as u32;
        words[4] = low.x.to_bits();
        words[5] = low.y.to_bits();
        words[6] = (1.0 / cell).to_bits();
        for (room, links) in linked.iter().take(kjk_game::lights::VIS_ROOMS).enumerate() {
            words[LINKS_AT + 4 * room..LINKS_AT + 4 * room + 4].copy_from_slice(&links.to_array());
        }
        let mut next = 0usize;
        for (at, list) in lists.iter().enumerate() {
            words[CELLS_AT + at] = ((next as u32) << 12) | list.len() as u32;
            for &index in list {
                let to = lists_at + ENTRY_WORDS * next;
                words[to..to + ENTRY_WORDS].copy_from_slice(&packed[index as usize]);
                next += 1;
            }
        }
        let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
        bevy::log::info!(
            "fitted lights: a grid of {columns} by {rows} cells of {cell:.1} m, {listed} entries, {:.1} lights a lit cell, {longest} at most",
            listed as f32 / lists.iter().filter(|list| !list.is_empty()).count().max(1) as f32
        );
        return bytes(&words[..lists_at + ENTRY_WORDS * listed]);
    }
    bevy::log::warn!(
        "fitted lights: {} lights could not fit in the grid",
        lights.len()
    );
    no_grid()
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    // The lamps' light on a character (`character_lamp_limit` in
    // `odyssey_fitted_lights.wesl`). All of it is kept up to full light. Above
    // that, more light never makes the character darker and never passes the
    // most. The numbers and the formula are read from the shaders themselves.
    let folder = ui::catalogue::root().join("crates/game_render/src");
    let source = |file: &str| std::fs::read_to_string(folder.join(file));
    let (bindings, shader) = match (
        source("odyssey_bindings.wesl"),
        source("odyssey_fitted_lights.wesl"),
    ) {
        (Ok(bindings), Ok(shader)) => (bindings, shader),
        (bindings, shader) => {
            let why = format!("{:?} {:?}", bindings.err(), shader.err());
            return vec![("the shaders of the lamps' light can be read", Err(why))];
        }
    };
    let number = |name: &str| -> f32 {
        (bindings.lines())
            .find_map(|line| line.strip_prefix(&format!("const {name}: f32 = ")))
            .and_then(|value| value.trim_end().trim_end_matches(';').parse().ok())
            .unwrap_or(f32::NAN)
    };
    let (full, most) = (number("CHAR_LAMPS_FULL"), number("CHAR_LAMPS_MOST"));
    let formula =
        "return (CHAR_LAMPS_FULL + room * (1.0 - exp((CHAR_LAMPS_FULL - level) / room))) / level;";
    let same_formula = shader.contains(formula);
    let shown = |level: f32| {
        if level <= full {
            level
        } else {
            full + (most - full) * (1.0 - ((full - level) / (most - full)).exp())
        }
    };
    let levels: Vec<f32> = (0..=400).map(|step| step as f32 * 0.05).collect();
    let character_ok = same_formula
        && full >= 1.0
        && most > full
        && most <= 2.0
        && levels
            .windows(2)
            .all(|pair| shown(pair[0]) <= shown(pair[1]))
        && levels.iter().all(|&level| shown(level) <= most)
        && (shown(full + 0.01) - (full + 0.01)).abs() < 1e-3;

    let nan_grid = grid(
        &[GridLight {
            position_radius: bevy::math::Vec4::new(f32::NAN, 0.0, 0.0, 10.0),
            colour: Vec3::ONE,
            way: bevy::math::Vec4::ZERO,
            aim: bevy::math::Vec4::ZERO,
            room: None,
            air: 1.0,
            bright: false,
        }],
        &[],
        &[],
    );
    let rt_gate_ok = !kjk_game::light_mode::rt_fitted_wanted_for(
        true,
        true,
        true,
        false,
        false,
        false,
        kjk_game::render_options::RtDirectMode::Off,
        false,
        false,
    ) && !kjk_game::light_mode::rt_fitted_wanted_for(
        true,
        true,
        false,
        false,
        false,
        false,
        kjk_game::render_options::RtDirectMode::Off,
        false,
        false,
    ) && kjk_game::light_mode::rt_fitted_wanted_for(
        true,
        true,
        false,
        false,
        true,
        true,
        kjk_game::render_options::RtDirectMode::Auto,
        true,
        true,
    );

    vec![
        (
            "lamps light a character fully up to full light and level off above it",
            check(
                character_ok,
                format!(
                    "full {full}, most {most}, 0.9 gives {:.3}, 5 gives {:.3}, formula in the shader: {same_formula}",
                    shown(0.9),
                    shown(5.0)
                ),
            ),
        ),
        (
            "non-finite lights do not stall fitted-lights grid building",
            check(
                nan_grid.len() == CELLS_AT * 4,
                format!("grid len {}", nan_grid.len()),
            ),
        ),
        (
            "Classic and RT-off presets skip RT fitted-lights building while Ultra enables it",
            check(rt_gate_ok, format!("rt_gate_ok={rt_gate_ok}")),
        ),
    ]
}
