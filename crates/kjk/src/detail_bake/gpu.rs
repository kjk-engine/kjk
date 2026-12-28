//! The bake from the fitted lights on the graphics card (`kjk detail-bake
//! --lights <file> --gpu`). It opens its own Vulkan or Metal device with wgpu's ray
//! queries, builds one acceleration structure from the rooms' blocking
//! triangles, and runs its passes as compute shaders (`gpu.wgsl`). The
//! texels and the lights are found on the CPU. It makes the bake the owner
//! judges:
//!
//! - **Soft shadows.** Each light casts `SAMPLES` rays a texel, spread over
//!   its lamp. A strip's rays spread along its length. A light that shines
//!   one way spreads them over a disc of `LAMP` metres across that way, and
//!   any other light over a ball of that size. The share a texel sees is
//!   then smoothed over its neighbours on the same surface
//!   (`smooth_shadows`), so a shadow's edge shows no steps of the texels.
//! - **More bounces.** The light is gathered `BOUNCES` times, each time from
//!   the direct light and the last bounce together.
//! - **One level for each room.** Each room's light from the lights is then
//!   scaled so that its mean stored level is that of the live look
//!   (`room_levels`).

mod day;
mod layers;
pub(super) use layers::Rings;

pub(crate) use day::Day;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use asset_odyssey::module::AreaIr;
use bevy::math::{IVec3, Vec2, Vec3};
use vfs::resolver::Resolver;
use wgpu::util::DeviceExt as _;

use super::{
    FAR_LIGHT, Facts, Field, Fitted, GAIN, GAMMA, LIFT, LIGHT_CELL, LightGrid, PLACE_BYTES,
    Point, SHORT, Still, Stored, Texels, WALL_RAYS, bounds, direct, directions, points,
    room_of_name, still_placeables, stored_level, texels, write_sets,
};
use crate::light_probes::Level;
use crate::room_lights::Reader;

/// How long the bake waits for the graphics card to finish one pass before
/// it fails. The owner's Windows card does a whole bake in about 13 seconds
/// in all, and one pass over every texel takes well under that, so a wait of
/// 30 seconds means the card is stuck.
const WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// How many shadow rays each light casts from a texel in the new bake.
const SAMPLES: u32 = 64;
/// The radius of a lamp that has no glass of its own, and twice the radius
/// across such a strip (metres). The soft shadows spread over it.
const LAMP: f32 = 0.15;
/// How far from a light's lamp a glowing triangle may lie and still be part
/// of its glass (metres). The lamp is the light's place moved back by `OFF`
/// against the way it shines, along the strip's length for a strip.
const LAMP_REACH: f32 = 0.6;
/// How near its lamp the nearest glowing triangle must lie to be the lamp's
/// glass (metres).
const LAMP_NEAR: f32 = 0.3;
/// How far a fitted light stands off its lamp (`fitted_lights::OFF`).
const OFF: f32 = 0.25;
/// How far a place on a lamp's glass is lifted off it, toward the light,
/// and how far short of it a shadow ray stops (metres).
const GLASS_LIFT: f32 = 0.01;
const GLASS_SHORT: f32 = 0.03;
/// How many times the new bake gathers bounced light.
const BOUNCES: usize = 3;
/// How many rays a texel casts for each bounce in the new bake. It is a
/// square, so the rays lie on a grid.
const BOUNCE_RAYS: u32 = 256;
/// How many texels one dispatch works on. A dispatch must end well within
/// the two seconds Windows gives the graphics card before it resets it.
const CHUNK: usize = 1 << 16;
/// How many places' results are read back at once (`Gpu::read_places`).
const READ_PLACES: usize = 1 << 20;
/// How many values one thread turns at a time when results are read back.
const READ_BLOCK: usize = 1 << 17;
/// How many rings of neighbouring texels the shadows are smoothed over.
const SMOOTH_RINGS: i64 = 2;
/// How many rings of neighbouring texels each bounce is smoothed over.
const BOUNCE_RINGS: i64 = 4;
/// The least and the most a room's light from the lights is scaled by.
const ROOM_LEAST: f32 = 0.8;
const ROOM_MOST: f32 = 2.0;
/// The mean stored level `b` aims at over the whole area: the live look's
/// mean on the Endar Spire, measured on 18 November 2026. It is one fixed
/// number, not read from the stored lightmaps.
const B_MEAN: f32 = 0.484;
/// `b`'s stored level is eased above `B_KNEE`, and reaches `B_KNEE +
/// B_OVER` at the most (`eased_level`).
const B_KNEE: f32 = 0.8;
const B_OVER: f32 = 0.45;
/// The least and the most a room's light in `b` is scaled by.
const B_LEAST: f32 = 0.5;
const B_MOST: f32 = 6.0;
/// Where a room's lamps do not reach its level in `b`, an even light shows
/// this share of the level.
const B_FILL_SHARE: f32 = 0.4;
/// A room shows some share of its stored level, and a lightmap of the room
/// that takes its fill from its stored light aims at that share of its own
/// stored level. The lightmap takes more of its stored light only when its
/// mean level is under this share of that aim. A lightmap nearer than that is
/// left as it is, because the lamps' light varies from one lightmap to the
/// next by about that much.
const B_MAP_SHORT: f32 = 0.8;
/// The least stored level of a texel that counts in a lightmap's share of its
/// stored light.
const B_MAP_LIT: f32 = 0.02;

/// A light this near a prop's box (metres) is held by the prop, which then
/// casts no shadow of it.
const LIGHT_ON_PROP: f32 = 0.5;
/// How many groups the props that hold a light are put in, each with its
/// own bit of the acceleration structure's instance mask, from
/// `HOLDER_MASK` up. The first two bits are the rooms' blocking triangles
/// and the lamps' glass (`gpu.wgsl`).
const HOLDER_GROUPS: usize = 6;
const HOLDER_MASK: u32 = 4;
/// The sides of a triangle that a bake without the placeables meets
/// (`Tri::sides` in `gpu.wgsl`): its front, and the front of a triangle
/// that lies on it facing the other way (`one_of_each`).
const MEASURED_FRONT: u32 = 1;
const MEASURED_BACK: u32 = 2;

const MODE_DIRECT_SOFT: u32 = 1;
const MODE_BOUNCE_NEW: u32 = 3;
const MODE_SKY: u32 = 4;
/// How many rays a texel casts toward the sun and over itself at the sky.
const SUN_RAYS: u32 = 16;
/// How many rays a texel casts toward a sun that has a width of its own.
/// It is a square number: the rays start from a grid over the texel.
const SHARP_SUN_RAYS: u32 = 144;
const SKY_RAYS: u32 = 64;
/// An upward texel or probe that sees more than `OPENING_TO` of the sky
/// is under the open sky (used to classify roofed vs courtyard rooms).
const OPENING_TO: f32 = 0.2;
/// A room is under a roof when less than `ROOFED_FROM` of its upward texels
/// lie under the open sky, and it is a courtyard when more than `ROOFED_TO`
/// do. In the Dantooine enclave the rooms under a roof have 0.05 at the
/// most and the two courtyards have 0.74 and 0.82.
const ROOFED_FROM: f32 = 0.1;
const ROOFED_TO: f32 = 0.3;
/// How many times the light that falls on it an opening shines with in a
/// room under a roof. All of the room's daylight comes through the opening
/// there. The light on a texel stops at the light that falls on the open
/// ground, so a texel that sees much of the sky is no brighter than the
/// ground outside. A courtyard keeps `OPENING_GAIN` and the rule above.
/// The owner walked the enclave on 19 November 2026 with every room at
/// `OPENING_GAIN` and wrote of the training room "shine down some more
/// light here", and of the council chamber "shine down even more light here
/// from the skylight (opening in the roof)".
const ROOF_GAIN: f32 = 8.0;
/// A texel is under the open sky when this share of its sky rays is free.
/// `--sun-fit` reads only such texels.
const FIT_OPEN: f32 = 0.3;

/// What the bake on the graphics card was asked for.
#[derive(Clone, Debug)]
pub(crate) struct GpuOptions {
    /// Print what the texels near this place see of each light, and what
    /// blocks it, on the CPU (metres: x, y, z and a radius).
    pub probe: Option<(Vec3, f32)>,
    /// A file of stated levels for `b`: one line for each room, its name and
    /// the mean stored level its texels should have. A room it does not
    /// list takes the level `b` works out for itself.
    pub levels: Option<std::path::PathBuf>,
    /// The area's sun and sky, where it has them.
    pub sun: Option<Sun>,
    /// Print the ways to the sun that fit the stored lightmaps best.
    pub sun_fit: bool,
    /// No room takes the even light. A room that its lamps, the sun and the
    /// sky cannot bring to its level stays darker. The owner said of the
    /// enclave on 18 November 2026: "we shouldnt have so much artificial
    /// light generated for the rooms. we want them naturally dark in the
    /// sides and then have the skylight come down in the middle".
    pub no_even: bool,
    /// The light a room takes where its lamps cannot reach its level is the
    /// room's own stored light, scaled, and not an even one. A room with no
    /// lamp that the level art shows was lit by lamps the games never
    /// shipped, and its stored lightmaps are all that is left of them. The
    /// even light made such rooms flat and grey, and no light left them
    /// black. The owner said of the Korriban tomb on 20 November 2026: "it
    /// seems to be some light they have baked in there from the ceiling",
    /// "We should make that one stronger and work with that".
    pub fill_stored: bool,
    /// Each texel of `b` shows at least this share of its stored linear
    /// light, as `floor.txt` asks of the game. A room may reach its level by
    /// its bright lightmaps alone, and a wall far from every lamp stayed
    /// black: the hall of stunt_18 showed a mean of 4 where the game shows
    /// 47 (22 November 2026). The owner asked for such a wall to be lit, on
    /// the darker side of the original. A module asks for it in
    /// `data/lights/bake.toml` with `floor`.
    pub floor: Option<f32>,
    /// `placeable-light`: each vertex is lit as a texel is.
    pub every_room: bool,
    /// A room with no walkable face shows its stored light in `b`, and not
    /// twice it. Taris's buildings beside a walkway glared at twice their
    /// light (owner, 21 November 2026).
    pub stored_backdrop: bool,
    /// The least a room's lamps are scaled by in `b`, where it is not
    /// `B_LEAST`. A ship's dark rooms have lamps that are too bright at
    /// half their strength.
    pub least: Option<f32>,
    /// The most a room's lamps are scaled by in `b`, where it is not
    /// `B_MOST`. A room's level counts its bright texels most, and where
    /// its lamps do not reach those, the most scale lights the rest of the
    /// room far above today. The Ebon Hawk's hold came out at 70 against
    /// today's 19 so.
    pub most: Option<f32>,
    /// The most a room's lamps are scaled by in the light the probes of `b`
    /// store, which characters, doors and placeables take, where it is not
    /// the room's own. On the Leviathan's bridge the walls need a low most.
    /// With it, the bridge's people came out nearly black.
    pub models_most: Option<f32>,
    /// A room's level is its level where the game lights it today: each
    /// texel counts by its stored level, in the room's target and in what
    /// the lamps are scaled to. A bake that reaches a room's plain mean is
    /// darker than today where a player looks. It spreads its light into
    /// the corners that the stored lightmaps leave black, and the floors
    /// and walls that they light take less. The owner walked the Dantooine
    /// enclave on 18 November 2026 and said: "its too dark overall
    /// everywhere".
    pub weigh: bool,
    /// The meshes that are skylights, by their node's name. A skylight
    /// sends the light that falls on it from the sun and the sky down into
    /// its room, evenly to every side. The Dantooine enclave's training room
    /// and council chamber have a plain ceiling with no lightmap, which the
    /// game draws at full white. The stored lightmaps under it are as
    /// bright as the courtyard's are under the open sky.
    pub skylights: Vec<String>,
    /// The placeables' meshes that have no skin and do not dangle
    /// (`kjk_game::placeable_light::bends`) block the rays where they rest.
    /// A placeable that holds a fitted light does not. Without this option
    /// the bake is the same as before to the last pixel.
    pub placeables: bool,
    /// Each vertex of each such mesh is a place of the passes, lit as a
    /// texel is, and set `b` gets `placeables.txt` (`write_placeables`).
    pub placeable_light: bool,
    /// The rooms that are the area's sky, by their model's name in lower
    /// case. They are not baked, and their meshes block no ray. Dxun's
    /// jungle (402dxn) draws its sky as the walls of a box, 402dxnz, about
    /// 400 m from the middle of the area. The box has two walkable faces,
    /// so the bake read its walls as solid ground, and they shaded every
    /// texel from the low sky and from the sun.
    pub sky_rooms: Vec<String>,
    /// How many times the sun's and the sky's light bounces, where it is
    /// not `BOUNCES`. In a cave or a roofed canyon, the only light is what
    /// comes in at the mouths and bounces along the walls, and each bounce
    /// carries it a few metres further in. With more bounces the light
    /// fades with the depth instead of stopping near the mouth. It is at
    /// least 1 (`--sky-bounces`).
    pub sky_bounces: Option<usize>,
    /// What each bounce of the sun's and the sky's light keeps, over what
    /// the surfaces' colours keep (1 is the surfaces' own). KOTOR's
    /// jungle textures are dark, and each bounce kept a tenth or so of the
    /// light, so the light that came in at a cave's mouth died within a
    /// few metres. Over 1, each bounce keeps more, as wet rock would, and
    /// the light reaches further in, fading with the depth.
    pub sky_bounce_gain: f32,
    /// No room counts as under a roof. A room whose floor sees little sky
    /// is otherwise lit as if a skylight sent the light of the open sky
    /// down into it (`ROOF_GAIN`), which suits a hall with a ceiling and
    /// openings in it. A canyon or a cave seen from outside is the
    /// opposite: its floor sees a thin strip of sky, and with the gain the
    /// deep part of it is lit almost as brightly as its mouth. With this
    /// option such a floor takes only the sky it sees and the light that
    /// bounces in.
    pub open_sky: bool,
    /// Minimum linear radiance floor in deep crevices for set `b` `.klm`
    /// lightmaps (0.0 leaves unlit dark corners as 3-bounce GI leaves them).
    pub ambient_floor: f32,
    /// Each room is held to a share of its own level, worked out in this
    /// bake, in place of a levels file from a first bake.
    pub levels_of: Option<LevelsOf>,
    /// Only set `b` is baked, for a person who edits the lights in the
    /// editor: no set `a`, no probes as text (the game reads
    /// `probes-hybrid.bin`), and the fastest compression for the files.
    /// Set `b` holds the same texels as a whole bake's.
    pub b_only: bool,
    /// Every lightmap takes half its new texels on each side, for a quick
    /// look. All else is as in a whole bake.
    pub draft: bool,
    /// The lightmaps leave out the suns' direct light and keep the rest:
    /// the sky, the suns' and the sky's bounces, and the lamps. The game
    /// then draws the suns live (`INDIRECT_FILE`).
    pub indirect_sun: bool,
    /// The moments of a day whose light this bake also makes, each part in a
    /// set of its own (`day`).
    pub day: Option<Day>,
}

/// The file in set `b` of a bake whose lightmaps leave out the suns' direct
/// light (`GpuOptions::indirect_sun`). The game draws the suns over such a
/// bake itself: with ray-traced direct light where it runs, else from each
/// texel's sunlit share in the lightmap's alpha.
pub const INDIRECT_FILE: &str = "indirect.txt";

/// How a bake holds its rooms to their own levels (`GpuOptions::levels_of`).
/// A share module used to bake twice: a first bake reported each room's
/// level, and a second bake was held to a share of it. That level needs no
/// ray of the lights. It is the mean of the stored lightmaps over the
/// room's counted texels (`original`), the same with each texel counted by
/// its own stored level (`lit`), or the level of the live look, whose light
/// is the lights' without shadows (`live`). On tat_m18aa and 401dxn the
/// levels of the held bake, which lets the placeables block the wall rays,
/// were those of the first bake to the last of the four decimals the log
/// gives (20 December 2026).
#[derive(Clone, Debug)]
pub(crate) struct LevelsOf {
    pub of: LevelKind,
    pub share: f32,
    /// The most a room aims at.
    pub ceiling: Option<f32>,
    /// Where the rooms' aims are written, as a levels file.
    pub out: Option<std::path::PathBuf>,
}

/// Which level of each room a bake holds it to (`LevelsOf`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum LevelKind {
    /// The mean of the stored lightmaps over the room's counted texels.
    Original,
    /// The same with each texel counted by its own stored level.
    Lit,
    /// The level of the live look.
    Live,
}

impl LevelKind {
    /// The kind named `name` as `--levels-of` and the levels files give
    /// it.
    pub(crate) fn named(name: &str) -> Option<LevelKind> {
        match name {
            "original" => Some(LevelKind::Original),
            "lit" => Some(LevelKind::Lit),
            "live" => Some(LevelKind::Live),
            _ => None,
        }
    }
}

impl std::fmt::Display for LevelKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LevelKind::Original => "original",
            LevelKind::Lit => "lit",
            LevelKind::Live => "live",
        })
    }
}

/// An area's sun and sky for set `b`. The games' files hold neither. The
/// owner walked the Dantooine enclave's first bake on 18 November 2026 and
/// said: "without the sun its all very dark" and "we should add the sun".
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sun {
    /// The way to the sun, a unit vector in game space.
    pub toward: Vec3,
    /// The stored level a surface that faces the sun squarely shows of it.
    pub colour: Vec3,
    /// The stored level a surface that sees the whole sky shows of it.
    pub sky: Vec3,
    /// A second sun, where the area has two: the way to it and its colour.
    /// Tatooine's sky shows two suns. The owner saw Anchorhead baked with
    /// one sun between them on 19 November 2026 and said: "it doesnt look
    /// like shadows are aligned with the actual suns".
    pub second: Option<(Vec3, Vec3)>,
    /// Half the width of each sun as the bake sees it (radians), where the
    /// area gives one. Its shadows are then sharp: a texel casts
    /// `SHARP_SUN_RAYS` rays from places spread over its own square, so an
    /// edge that crosses the texel shades it by the share it covers. Without
    /// one the sun is `SUN_WIDTH` wide in the shader and every ray starts at
    /// the texel's middle. The owner walked Anchorhead on 19 November 2026
    /// and said of its shadows: "why is the shadow from this wall so
    /// scattered at the edge?", "shadow here looks blocky like a staircase"
    /// and "why is no shadow cast from that tower?".
    pub width: Option<f32>,
    /// The sky's brightness at the horizon over its brightness straight up.
    /// Between the two it changes with the sine of the height over the
    /// horizon. 1 is a sky of one brightness, the same as before. 1/3 is
    /// the standard overcast sky of the CIE, three times as bright
    /// straight up as at the horizon. Over 1, the low sky that shows
    /// through a canyon's openings is the brightest. `sky` stays what a
    /// level surface under the whole sky sees, whatever the shape.
    pub horizon: f32,
    /// The reach of the lit mist in metres, 0 for none. A ray toward the
    /// sky that meets a surface `t` metres away still brings the share
    /// `1 - exp(-t / mist)` of the sky's light, the light of the mist on
    /// its way. Dxun's canyon corridor is a roofed cave whose floor sees
    /// almost no sky. With mist its mouths and the canyon's openings glow,
    /// and the light falls off into shade inside, where every ray meets
    /// rock within a few metres.
    pub mist: f32,
    /// The least share of the sky's light a ray toward the sky brings when
    /// it meets a floor, 0 for none. A wall and a roof take none of it, and
    /// a slope a share between. It is a fill in the sky's colour for the
    /// floors of a roofed canyon: the references of Dxun's canyon corridor
    /// light its floor nearly as brightly as the open bank outside, with a
    /// dark roof and walls lit from the openings. The Neon judge of
    /// 2026-12-18 found the walls flat when they took it too.
    /// It may be over 1, up to 2: a covered floor then takes more than the
    /// open sky gives, as the references' wet cave floor shows.
    pub least: f32,
    /// The share of `least` that a wall or a roof takes, 0 for none. The
    /// walls of a roofed canyon lit only from its openings fell almost
    /// black, darker than the references' slate (2026-12-18).
    pub least_walls: f32,
    /// How bright the lit mist is against the sky, 1 the same. A ray
    /// that meets a surface far off brings this much more of the mist's
    /// light (`--sky-mist`). The mist seen through a cave's mouth can then
    /// glow brighter than the sky above without a horizon gain, which also
    /// lit every upright surface under the open sky, the main character
    /// and the props among them, twice as brightly as the ground
    /// (2026-12-18).
    pub mist_gain: f32,
    /// Whether the least share (`least`) lights a texel without adding to
    /// its main light's direction (`--sky-least-undirected`). The share
    /// comes from every way at once, so on a covered floor it turned the
    /// directional lightmap's way straight up, with little strength. The
    /// wet film of Dxun's canyon corridor reads that way for its glints,
    /// which the references show toward the cave mouths (ground plan step 2,
    /// 2026-12-18). Off, the direction counts it, as before.
    pub least_undirected: bool,
}

impl Sun {
    /// This sun with the ways and the colours of `text`, as `--sun` gives
    /// them: nine numbers, six more for a second sun, and one last for half
    /// the suns' width. None for another count or a word that is no number.
    pub(crate) fn with_lights(self, text: &str) -> Option<Sun> {
        let v: Vec<f32> = (text.split_whitespace().map(str::parse).collect::<Result<_, _>>()).ok()?;
        if !matches!(v.len(), 9 | 10 | 15 | 16) {
            return None;
        }
        let three = |at: usize| Vec3::new(v[at], v[at + 1], v[at + 2]);
        let width = (v.len() % 3 == 1).then(|| v[v.len() - 1]);
        Some(Sun {
            toward: three(0).normalize_or_zero(),
            colour: three(3),
            sky: three(6),
            second: (v.len() >= 15).then(|| (three(9).normalize_or_zero(), three(12))),
            width,
            ..self
        })
    }

    /// `Params::sky` in the shader: the horizon's share, and what a level
    /// surface under the whole sky sees of it. Its rays come about the
    /// normal by the cosine, so it sees the mean of `h + (1 - h) z` with z
    /// weighted by `2 z`: `h + (1 - h) 2/3`.
    fn sky_shape(&self) -> [f32; 8] {
        let h = self.horizon;
        [
            h,
            h + (1.0 - h) * 2.0 / 3.0,
            self.mist,
            self.least,
            self.least_walls,
            self.mist_gain,
            f32::from(u8::from(self.least_undirected)),
            0.0,
        ]
    }

    /// The light that falls on a level surface under the open sky, linear.
    fn on_level_ground(&self) -> Vec3 {
        let second = self
            .second
            .map_or(Vec3::ZERO, |(toward, colour)| colour.powf(GAMMA) * toward.z.max(0.0));
        self.colour.powf(GAMMA) * self.toward.z.max(0.0) + second + self.sky.powf(GAMMA)
    }
}

/// The graphics card's own time for the work since the last stage ended,
/// in nanoseconds, from its timestamp queries (`Timer`).
static GPU_NANOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether the bake prints its stages' times (`KJK_BAKE_LAPS`).
fn laps() -> bool {
    std::env::var_os("KJK_BAKE_LAPS").is_some()
}

/// The graphics card's timestamp queries, which time each compute pass on
/// the card itself. The bake asks for them only under `KJK_BAKE_LAPS`, and
/// only where the card has them.
struct Timer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    /// Nanoseconds for each step of a timestamp.
    period: f32,
    /// How many passes of the submission being recorded are timed.
    used: std::sync::atomic::AtomicU32,
}

/// The most passes of one submission that are timed. A pass beyond it is
/// not timed.
const TIMED_MOST: u32 = 512;

/// The graphics card, opened for the bake.
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    /// The errors wgpu reported. A pass that ends with one fails the bake.
    errors: Arc<Mutex<Vec<String>>>,
    timer: Option<Timer>,
    receipts: Receipts,
    /// How many places each chunk of the pass that runs worked on
    /// (`counted` in `gpu.wgsl`).
    counted: wgpu::Buffer,
    /// How many chunks of a pass the card holds at once. On Metal it is one.
    /// With many at once, an M4 Max still gave one chunk in some thousands
    /// slightly wrong light, which no count shows (27 December 2026). One at
    /// a time is as fast. Vulkan on an RTX 4080 needs no limit.
    at_once: usize,
}

/// A sign that the card came to the end of each submission. wgpu takes a
/// command buffer that Metal stopped for a finished one, so the last command
/// of each submission copies a one into its own place. That alone is no
/// proof: on 27 December 2026 an M4 Max left out the passes of ten
/// submissions, whose copies it did. Whole blocks of the Dune Sea's light
/// were wrong without an error. Each pass therefore also counts what it
/// works on (`Gpu::counted`).
struct Receipts {
    ones: wgpu::Buffer,
    given: wgpu::Buffer,
    /// How many submissions since the last look have a place.
    used: std::sync::atomic::AtomicU32,
}

/// The most chunks of one pass, each of which counts its places.
const CHUNKS_MOST: usize = 4096;
/// The bytes of one place in the buffer the passes read (`Scene::place`).
const PLACE_SENT: usize = 32;
/// The most submissions between two looks at the receipts.
const RECEIPTS_MOST: u32 = 4096;
/// How many times work that the card stopped is given to it.
const TRIES: usize = 4;

impl Gpu {
    fn open() -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(|error| format!("no Vulkan or Metal graphics card: {error}"))?;
        let info = adapter.get_info();
        let mut features = wgpu::Features::EXPERIMENTAL_RAY_QUERY;
        if !adapter.features().contains(features) {
            return Err(format!("{} has no ray queries under wgpu", info.name));
        }
        let timed = laps() && adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        if timed {
            features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("detail_bake"),
            required_features: features,
            required_limits: adapter.limits(),
            // SAFETY: the ray queries are an experimental feature of wgpu.
            // The game's Ultra shadows use the same feature on this device.
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|error| format!("{}: {error}", info.name))?;
        let errors: Arc<Mutex<Vec<String>>> = Arc::default();
        let kept = errors.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            kept.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(error.to_string());
        }));
        let kept = errors.clone();
        device.set_device_lost_callback(move |reason, message| {
            kept.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(format!("device lost ({reason:?}): {message}"));
        });
        let timer = timed.then(|| Timer {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("detail_bake_timer"),
                ty: wgpu::QueryType::Timestamp,
                count: 2 * TIMED_MOST,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("detail_bake_timer_resolve"),
                size: 16 * u64::from(TIMED_MOST),
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("detail_bake_timer_read"),
                size: 16 * u64::from(TIMED_MOST),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period: queue.get_timestamp_period(),
            used: std::sync::atomic::AtomicU32::new(0),
        });
        if laps() && timer.is_none() {
            eprintln!("  {} has no timestamp queries: the passes are timed by their waits alone", info.name);
        }
        let of_receipts = |label: &str, usage: wgpu::BufferUsages, ones: bool| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: &word_bytes(&vec![u32::from(ones); RECEIPTS_MOST as usize]),
                usage,
            })
        };
        let counted = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("detail_bake_counted"),
            size: 4 * CHUNKS_MOST as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let receipts = Receipts {
            ones: of_receipts("detail_bake_ones", wgpu::BufferUsages::COPY_SRC, true),
            given: of_receipts("detail_bake_receipts", wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, false),
            used: std::sync::atomic::AtomicU32::new(0),
        };
        Ok(Gpu {
            device,
            queue,
            name: format!("{} ({:?}, driver {})", info.name, info.backend, info.driver_info),
            errors,
            timer,
            receipts,
            counted,
            at_once: if info.backend == wgpu::Backend::Metal { 1 } else { usize::MAX },
        })
    }

    /// Submits `encoder`'s commands with a receipt after them.
    fn submit(&self, mut encoder: wgpu::CommandEncoder) -> wgpu::SubmissionIndex {
        let place = self.receipts.used.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if place < RECEIPTS_MOST {
            encoder.copy_buffer_to_buffer(&self.receipts.ones, 4 * u64::from(place), &self.receipts.given, 4 * u64::from(place), 4);
        }
        self.queue.submit([encoder.finish()])
    }

    /// Which submissions since the last look the card finished, in their
    /// order, after they were waited for.
    fn finished(&self) -> Result<Vec<bool>, String> {
        let used = self.receipts.used.swap(0, std::sync::atomic::Ordering::Relaxed);
        if used > RECEIPTS_MOST {
            return Err(format!("{used} submissions at once are more than {RECEIPTS_MOST}"));
        }
        let size = 4 * u64::from(used.max(1));
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("detail_bake_read_receipts"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_buffer_to_buffer(&self.receipts.given, 0, &staging, 0, size);
        encoder.clear_buffer(&self.receipts.given, 0, None);
        self.queue.submit([encoder.finish()]);
        let ones: Vec<u32> = self.map(&staging, |bytes: &[u8; 4]| u32::from_le_bytes(*bytes))?;
        Ok(ones.into_iter().take(used as usize).map(|one| one == 1).collect())
    }

    /// Runs the commands that `record` writes, waits for them, and gives them
    /// to the card again where it did not do them all. The commands must
    /// give the same when they run twice. `counts` holds how many items each
    /// of their passes works on, by the pass's place in `counted`.
    fn checked(&self, step: &str, counts: &[(u32, usize)], record: impl Fn(&mut wgpu::CommandEncoder)) -> Result<(), String> {
        for _ in 0..TRIES {
            self.forget_timestamps();
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            if !counts.is_empty() {
                encoder.clear_buffer(&self.counted, 0, None);
            }
            record(&mut encoder);
            self.resolve_timestamps(&mut encoder);
            self.submit(encoder);
            self.wait(step)?;
            let finished = self.finished()?.iter().all(|finished| *finished);
            let took = self.took()?;
            let counted = match counts.iter().map(|(place, _)| *place as usize + 1).max() {
                Some(places) => self.counts(places)?,
                None => Vec::new(),
            };
            let all = counts.iter().all(|&(place, items)| counted[place as usize] as usize == items);
            if finished && all {
                if let Some(seconds) = took {
                    eprintln!("  the graphics card's own time for {step}: {:.3} ms", seconds * 1e3);
                }
                return Ok(());
            }
            eprintln!("detail-bake: the graphics card left out a part of {step}, so it runs again");
        }
        self.forget_timestamps();
        Err(format!("the graphics card left out a part of {step} {TRIES} times. It may be too busy or out of memory"))
    }

    /// The first `places` numbers of `counted`.
    fn counts(&self, places: usize) -> Result<Vec<u32>, String> {
        self.read_as(&self.counted, (0, 4 * places), |bytes: &[u8; 4]| u32::from_le_bytes(*bytes))
    }

    /// Waits for `staging` and reads each `N` bytes of it as `value` says.
    fn map<const N: usize, T: Send>(&self, staging: &wgpu::Buffer, value: impl Fn(&[u8; N]) -> T + Sync) -> Result<Vec<T>, String> {
        let mapped: Arc<Mutex<Option<Result<(), wgpu::BufferAsyncError>>>> = Arc::default();
        let kept = mapped.clone();
        staging.map_async(wgpu::MapMode::Read, .., move |result| {
            *kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
        });
        self.wait("reading the results back")?;
        match mapped.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            Some(Ok(())) => {}
            Some(Err(error)) => return Err(format!("reading a buffer back: {error}")),
            None => return Err("reading a buffer back: it was never mapped".into()),
        }
        let values = {
            let view = staging.get_mapped_range(..).map_err(|error| format!("reading a buffer back: {error}"))?;
            let bytes: &[u8] = &view;
            let items = bytes.as_chunks::<N>().0;
            let blocks: Vec<Vec<T>> = crate::room_light_fit::parallel_on(
                (crate::room_light_fit::threads(), 1),
                items.len().div_ceil(READ_BLOCK),
                |block| items[block * READ_BLOCK..items.len().min((block + 1) * READ_BLOCK)].iter().map(&value).collect(),
            );
            let mut values = Vec::with_capacity(items.len());
            blocks.into_iter().for_each(|block| values.extend(block));
            values
        };
        staging.unmap();
        Ok(values)
    }

    /// The timestamps a compute pass writes at its start and its end, when
    /// the bake times its passes. Each pass of a submission takes the next
    /// two queries.
    fn timestamps(&self) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let timer = self.timer.as_ref()?;
        let pass = timer.used.load(std::sync::atomic::Ordering::Relaxed);
        if pass >= TIMED_MOST {
            return None;
        }
        timer.used.store(pass + 1, std::sync::atomic::Ordering::Relaxed);
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &timer.set,
            beginning_of_pass_write_index: Some(2 * pass),
            end_of_pass_write_index: Some(2 * pass + 1),
        })
    }

    /// Forgets the timed passes of a submission that failed, so the next
    /// submission's passes take the first queries again.
    fn forget_timestamps(&self) {
        if let Some(timer) = &self.timer {
            timer.used.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Copies the timed passes' timestamps where `took` reads them. It goes
    /// in the same encoder, after the passes.
    fn resolve_timestamps(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(timer) = &self.timer {
            let used = timer.used.load(std::sync::atomic::Ordering::Relaxed);
            if used > 0 {
                encoder.resolve_query_set(&timer.set, 0..2 * used, &timer.resolve, 0);
                encoder.copy_buffer_to_buffer(&timer.resolve, 0, &timer.read, 0, 16 * u64::from(used));
            }
        }
    }

    /// The card's own time for the timed passes of the last submission, in
    /// seconds, after it was waited for. It is added to `GPU_NANOS`.
    fn took(&self) -> Result<Option<f64>, String> {
        let Some(timer) = &self.timer else {
            return Ok(None);
        };
        let used = timer.used.swap(0, std::sync::atomic::Ordering::Relaxed);
        if used == 0 {
            return Ok(Some(0.0));
        }
        let mapped: Arc<Mutex<Option<Result<(), wgpu::BufferAsyncError>>>> = Arc::default();
        let kept = mapped.clone();
        timer.read.map_async(wgpu::MapMode::Read, ..16 * u64::from(used), move |result| {
            *kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(WAIT_LIMIT),
            })
            .map_err(|error| format!("reading the timestamps: {error}"))?;
        if let Some(Err(error)) = mapped.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            return Err(format!("reading the timestamps: {error}"));
        }
        let ticks: u64 = {
            let view = timer
                .read
                .get_mapped_range(..16 * u64::from(used))
                .map_err(|error| format!("reading the timestamps: {error}"))?;
            let tick = |k: usize| u64::from_le_bytes(view[8 * k..8 * k + 8].try_into().unwrap_or([0; 8]));
            (0..used as usize).map(|pass| tick(2 * pass + 1).saturating_sub(tick(2 * pass))).sum()
        };
        timer.read.unmap();
        let nanos = (ticks as f64 * f64::from(timer.period)).round();
        GPU_NANOS.fetch_add(nanos as u64, std::sync::atomic::Ordering::Relaxed);
        Ok(Some(nanos / 1e9))
    }

    /// Waits for the graphics card to finish `step` and fails with the first
    /// error wgpu reported. After `WAIT_LIMIT` the bake prints why and ends
    /// the process at once. wgpu panics when it drops a device whose work
    /// never finished, and that panic would hide the message.
    fn wait(&self, step: &str) -> Result<(), String> {
        self.wait_each(Vec::new(), step)
    }

    /// Waits for one submission of `step`.
    fn wait_for(&self, submission: wgpu::SubmissionIndex, step: &str) -> Result<(), String> {
        (self.device.poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: Some(WAIT_LIMIT) }))
            .map(|_| ())
            .map_err(|error| format!("waiting for the graphics card to finish {step}: {error}"))
    }

    /// `wait`, with `WAIT_LIMIT` for each submission of `submitted` in turn
    /// and then for all the work left. A pass that submitted many chunks
    /// without a wait between them gets the limit for each chunk, as when
    /// it waited after each.
    fn wait_each(&self, submitted: Vec<wgpu::SubmissionIndex>, step: &str) -> Result<(), String> {
        let started = Instant::now();
        let waited = (submitted.into_iter().map(Some))
            .chain([None])
            .try_for_each(|submission_index| {
                self.device
                    .poll(wgpu::PollType::Wait {
                        submission_index,
                        timeout: Some(WAIT_LIMIT),
                    })
                    .map(|_| ())
            });
        match waited {
            Ok(()) => {}
            Err(wgpu::PollError::Timeout) => {
                eprintln!(
                    "detail-bake: the graphics card did not finish {step} in {} seconds. A shader that never ends, \
                     or a command buffer that the card stopped, keeps wgpu waiting for ever on Metal.",
                    WAIT_LIMIT.as_secs()
                );
                std::process::exit(1);
            }
            Err(error) => return Err(format!("waiting for the graphics card to finish {step}: {error}")),
        }
        if laps() {
            eprintln!("  the graphics card finished {step} in {:.4} s", started.elapsed().as_secs_f64());
        }
        let errors = self
            .errors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match errors.first() {
            Some(error) => Err(format!("wgpu: {error}")),
            None => Ok(()),
        }
    }

    /// The most bytes this card binds of one storage buffer. A buffer can
    /// be no larger than `max_buffer_size` either, so the smaller limit
    /// counts. The limits differ from card to card.
    fn binding_most(&self) -> usize {
        let limits = self.device.limits();
        let most = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
        usize::try_from(most).unwrap_or(usize::MAX)
    }

    fn buffer(&self, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        // A binding may not be empty, so an empty list gets one blank value.
        let blank = [0u8; 16];
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: if bytes.is_empty() { &blank } else { bytes },
                usage,
            })
    }

    fn storage(&self, label: &str, bytes: &[u8]) -> wgpu::Buffer {
        self.buffer(
            label,
            bytes,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        )
    }

    /// A buffer of `count` items of `N` floats, sent to the card in pieces, so
    /// that no second copy of the whole of it waits on the way.
    fn filled<const N: usize>(&self, label: &str, count: usize, value: impl Fn(usize) -> [f32; N] + Sync) -> Result<wgpu::Buffer, String> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (4 * N * count).max(16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.fill(&buffer, count, value)?;
        Ok(buffer)
    }

    /// Writes `count` items of `N` floats into `buffer`, as `filled` does.
    fn fill<const N: usize>(&self, buffer: &wgpu::Buffer, count: usize, value: impl Fn(usize) -> [f32; N] + Sync) -> Result<(), String> {
        for first in (0..count).step_by(READ_PLACES) {
            let items = super::parallel(READ_PLACES.min(count - first), |k| value(first + k));
            let bytes: Vec<u8> = items.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
            self.queue.write_buffer(buffer, (4 * N * first) as u64, &bytes);
            self.wait_for(self.queue.submit([]), "sending the scene")?;
        }
        Ok(())
    }

    /// The contents of `buffer` as values of four floats.
    fn read(&self, buffer: &wgpu::Buffer) -> Result<Vec<[f32; 4]>, String> {
        self.read_as(buffer, (0, buffer.size() as usize), |value: &[u8; 16]| {
            std::array::from_fn(|k| f32::from_le_bytes([value[4 * k], value[4 * k + 1], value[4 * k + 2], value[4 * k + 3]]))
        })
    }

    /// What `value` takes of the four values that a pass left for each of
    /// `count` places from place `first`. They are read a piece at a time,
    /// because the four values of all places take more memory than what the
    /// bake keeps of them.
    fn read_places<T: Send>(
        &self,
        results: &wgpu::Buffer,
        (first, count): (usize, usize),
        value: impl Fn([[f32; 4]; 4]) -> T + Sync,
    ) -> Result<Vec<T>, String> {
        let mut values = Vec::with_capacity(count);
        for from in (0..count).step_by(READ_PLACES) {
            let places = READ_PLACES.min(count - from);
            values.extend(self.read_as(results, (PLACE_BYTES * (first + from), PLACE_BYTES * places), |bytes: &[u8; PLACE_BYTES]| {
                value(std::array::from_fn(|k| {
                    std::array::from_fn(|c| {
                        let at = 16 * k + 4 * c;
                        f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
                    })
                }))
            })?);
        }
        Ok(values)
    }

    /// `size` bytes of `buffer` from byte `first`, each `N` bytes read as
    /// `value` says.
    fn read_as<const N: usize, T: Send>(
        &self,
        buffer: &wgpu::Buffer,
        (first, size): (usize, usize),
        value: impl Fn(&[u8; N]) -> T + Sync,
    ) -> Result<Vec<T>, String> {
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("detail_bake_read"),
            size: size as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.checked("copying the results", &[], |encoder| {
            encoder.copy_buffer_to_buffer(buffer, first as u64, &staging, 0, size as u64);
        })?;
        self.map(&staging, value)
    }
}

fn mode_name(mode: u32) -> &'static str {
    match mode {
        MODE_DIRECT_SOFT => "soft direct light",
        MODE_BOUNCE_NEW => "bounce",
        MODE_SKY => "sun and sky",
        _ => "unknown",
    }
}

fn float_bytes(values: &[[f32; 4]]) -> Vec<u8> {
    values
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn word_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn four(v: Vec3, w: f32) -> [f32; 4] {
    [v.x, v.y, v.z, w]
}

/// A place the direct pass works on: a new texel, or the middle of a room
/// triangle.
struct Place {
    at: Vec3,
    normal: Vec3,
    shading: Option<Vec3>,
    /// A new texel's side in the room (metres), and 0 for a triangle's
    /// middle.
    side: f32,
}

/// The compute passes and their buffers.
struct Passes<'g> {
    gpu: &'g Gpu,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    params: wgpu::Buffer,
    /// The place whose results lie first in `results` (`Params::window`).
    window: std::cell::Cell<usize>,
    /// The sky's shape, for `Params::sky` and `Params::sky2`
    /// (`Sun::sky_shape`).
    sky: [f32; 8],
    /// How many places, from the first, the direct pass also tells whether
    /// they count as a bake without the placeables sees them
    /// (`Params::first_run`). It is the number of texels when the bake works
    /// out its levels, and 0 otherwise.
    first_run: u32,
    tri_light: wgpu::Buffer,
    results: wgpu::Buffer,
}

impl Passes<'_> {
    /// Runs a pass over the places `from` to `from + count` and gives `take`
    /// what `value` keeps of the four values it leaves for each place, a piece
    /// at a time. `results` holds one piece (`READ_PLACES`), because the four
    /// values of all places take far more memory than what is kept of them.
    fn read<T: Send>(
        &self,
        mode: u32,
        (from, count): (usize, usize),
        numbers: (u32, u32, u32),
        (toward, width): (Vec3, f32),
        value: impl Fn([[f32; 4]; 4]) -> T + Sync,
        mut take: impl FnMut(Vec<T>),
    ) -> Result<(), String> {
        for first in (from..from + count).step_by(READ_PLACES) {
            let places = READ_PLACES.min(from + count - first);
            self.window.set(first);
            self.run_from(mode, (first, places), numbers, toward, width)?;
            take(self.gpu.read_places(&self.results, (0, places), &value)?);
        }
        self.window.set(0);
        Ok(())
    }

    /// `run_with` for a pass that leaves its results in `results`.
    fn run_from(
        &self,
        mode: u32,
        range: (usize, usize),
        numbers: (u32, u32, u32),
        toward: Vec3,
        width: f32,
    ) -> Result<(), String> {
        self.run_with((&self.pipeline, None), mode, range, numbers, (toward, width), TRIES)
    }

    /// The pass `pipeline` over the places `from` to `from + count`, with the
    /// buffers of `own` beside the passes' own (`layers`). A chunk that the
    /// card stopped is given to it again, up to `tries` times in all. A pass
    /// that adds to what is there has one try.
    ///
    /// The chunks are submitted one after the other with no wait between
    /// them, up to `Gpu::at_once`, so the card is kept busy. Each
    /// chunk is still a submission of its own, short enough for the two
    /// seconds Windows gives a submission.
    fn run_with(
        &self,
        (pipeline, own): (&wgpu::ComputePipeline, Option<&wgpu::BindGroup>),
        mode: u32,
        (from, count): (usize, usize),
        numbers: (u32, u32, u32),
        sun: (Vec3, f32),
        tries: usize,
    ) -> Result<(), String> {
        let end = from + count;
        let step = format!("the {} pass over places {from} to {end}", mode_name(mode));
        let mut chunks: Vec<usize> = (from..end).step_by(CHUNK).collect();
        if chunks.len() > CHUNKS_MOST {
            return Err(format!("{step} has {} chunks, more than {CHUNKS_MOST}", chunks.len()));
        }
        for _ in 0..tries {
            self.gpu.forget_timestamps();
            self.gpu.checked("clearing the counts", &[], |encoder| encoder.clear_buffer(&self.gpu.counted, 0, None))?;
            let mut waiting = std::collections::VecDeque::new();
            for (k, &first) in chunks.iter().enumerate() {
                if waiting.len() >= self.gpu.at_once
                    && let Some(oldest) = waiting.pop_front()
                {
                    self.gpu.wait_for(oldest, &step)?;
                }
                let last = k + 1 == chunks.len();
                waiting.push_back(self.submit((pipeline, own), mode, (first, CHUNK.min(end - first), k, last), numbers, sun));
            }
            if let Err(error) = self.gpu.wait_each(waiting.into(), &step) {
                self.gpu.forget_timestamps();
                return Err(error);
            }
            let finished = self.gpu.finished()?;
            let took = self.gpu.took()?;
            let counted = self.gpu.counts(chunks.len())?;
            chunks = (chunks.into_iter().zip(finished).zip(counted))
                .filter(|&((first, finished), counted)| {
                    let asked = CHUNK.min(end - first) as u32;
                    if counted != asked {
                        eprintln!("  the chunk from place {first} worked on {counted} places of {asked}, receipt {finished}");
                    }
                    !finished || counted != asked
                })
                .map(|((chunk, _), _)| chunk)
                .collect();
            if chunks.is_empty() {
                if let Some(seconds) = took {
                    eprintln!("  the graphics card's own time for {step}: {:.3} ms", seconds * 1e3);
                }
                return Ok(());
            }
            eprintln!("detail-bake: the graphics card left out {} parts of {step}", chunks.len());
        }
        self.gpu.forget_timestamps();
        Err(format!("the graphics card left out a part of {step}. It may be too busy or out of memory"))
    }

    /// Submits one chunk of a pass: `size` places from `first`. The last
    /// chunk of the pass copies the pass's timestamps.
    fn submit(
        &self,
        (pipeline, own): (&wgpu::ComputePipeline, Option<&wgpu::BindGroup>),
        mode: u32,
        (first, size, number, last): (usize, usize, usize, bool),
        (samples, rays, seed): (u32, u32, u32),
        (toward, width): (Vec3, f32),
    ) -> wgpu::SubmissionIndex {
        let mut params = word_bytes(&[first as u32, size as u32, mode, samples, rays, seed, self.first_run]);
        params.extend(LIFT.to_le_bytes());
        params.extend(four(toward, width).iter().flat_map(|value| value.to_le_bytes()));
        params.extend(self.sky[..7].iter().flat_map(|value| value.to_le_bytes()));
        params.extend((number as u32).to_le_bytes());
        params.extend(word_bytes(&[self.window.get() as u32, 0, 0, 0]));
        self.gpu.queue.write_buffer(&self.params, 0, &params);
        let mut encoder = self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("detail_bake"),
                timestamp_writes: self.gpu.timestamps(),
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            if let Some(own) = own {
                pass.set_bind_group(1, own, &[]);
            }
            pass.dispatch_workgroups(size.div_ceil(64) as u32, 1, 1);
        }
        if last {
            self.gpu.resolve_timestamps(&mut encoder);
        }
        self.gpu.submit(encoder)
    }
}

/// `tris` without the triangles that lie on an earlier one of `tris`, with
/// the same three corners (`welded_corners`). Which of two such triangles
/// a ray query meets first depends on how the acceleration structure was
/// built, and on 401dxn it changed from one build to the next. That changed
/// which texels counted (`counts` in `gpu.wgsl`), and so the sunlit share and the
/// colours of the texels near them. The triangle with the lowest number
/// stays. A triangle that faces the other way is its twin, in `twins`: a
/// ray that meets the triangle from behind takes the twin's facts.
///
/// `sides` gives each triangle that stays the sides a bake without the
/// placeables would meet (`MEASURED_FRONT` and `MEASURED_BACK`), from the
/// triangles of its set that are not a placeable's.
fn one_of_each(
    tris: &[u32],
    (welded, facts): (&[[u32; 3]], &[Facts]),
    twins: &mut [Option<u32>],
    sides: &mut [u32],
) -> Vec<u32> {
    let key = |t: u32| {
        let mut corners = welded[t as usize];
        corners.sort_unstable();
        corners
    };
    let mut first: super::FastMap<[u32; 3], u32> = super::FastMap::default();
    let mut kept = Vec::with_capacity(tris.len());
    for &t in tris {
        match first.get(&key(t)) {
            None => {
                first.insert(key(t), t);
                kept.push(t);
            }
            Some(&stays) => {
                let facing_away = facts[t as usize].normal.dot(facts[stays as usize].normal) < 0.0;
                if facing_away && twins[stays as usize].is_none() {
                    twins[stays as usize] = Some(t);
                }
                if !facts[t as usize].placeable {
                    sides[stays as usize] |= if facing_away { MEASURED_BACK } else { MEASURED_FRONT };
                }
            }
        }
    }
    kept
}

/// A corner's coordinates as bits, with -0.0 taken as 0.0.
fn corner_bits(corner: Vec3) -> [u32; 3] {
    corner.to_array().map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

/// How far apart two corners may lie and still be one corner
/// (`welded_corners`), in metres.
const SAME_CORNER: f32 = 1e-4;

/// The number of each corner of each of `surfaces`, where corners closer
/// than `SAME_CORNER` have one number. Two meshes can place one surface
/// with corners that differ in their last bits, as end_m01aa's two
/// trims of `lhr_trim03` do, and their triangles then lie on each other
/// as surely as triangles with equal corners (`one_of_each`). A corner
/// takes the number of the first corner within `SAME_CORNER` of it, in the
/// order of the triangles, so the numbers are the same in every bake.
fn welded_corners(surfaces: &[super::Corners]) -> Vec<[u32; 3]> {
    // A cell is larger than `SAME_CORNER`, so a corner within it of
    // another lies in the other's cell or in a cell next to it on a side
    // that it is near.
    let cell_size = 4.0 * SAME_CORNER;
    let mut exact: super::FastMap<[u32; 3], u32> = super::FastMap::default();
    let mut cells: super::FastMap<IVec3, Vec<u32>> = super::FastMap::default();
    let mut places: Vec<Vec3> = Vec::new();
    let mut number = |corner: Vec3| -> u32 {
        if let Some(&known) = exact.get(&corner_bits(corner)) {
            return known;
        }
        let scaled = corner / cell_size;
        let home = scaled.floor();
        let low = (scaled - home).cmplt(Vec3::splat(0.25));
        let high = (scaled - home).cmpgt(Vec3::splat(0.75));
        let steps = |axis: usize| {
            let mut steps = vec![0];
            if low.test(axis) {
                steps.push(-1);
            }
            if high.test(axis) {
                steps.push(1);
            }
            steps
        };
        let home = home.as_ivec3();
        let mut found = None;
        'search: for dx in steps(0) {
            for dy in steps(1) {
                for dz in steps(2) {
                    let Some(near) = cells.get(&(home + IVec3::new(dx, dy, dz))) else {
                        continue;
                    };
                    if let Some(&id) = near.iter().find(|&&id| places[id as usize].distance(corner) <= SAME_CORNER) {
                        found = Some(id);
                        break 'search;
                    }
                }
            }
        }
        let id = found.unwrap_or_else(|| {
            let id = places.len() as u32;
            places.push(corner);
            cells.entry(home).or_default().push(id);
            id
        });
        exact.insert(corner_bits(corner), id);
        id
    };
    surfaces.iter().map(|corners| corners.map(&mut number)).collect()
}

/// The values of four floats of one triangle in the shader (`Tri` in
/// `gpu.wgsl`).
const TRI_VALUES: usize = 6;

/// `values` (`Tri` in `gpu.wgsl`, `TRI_VALUES` to a triangle) with each
/// twin's texture coordinates in the order of the corners of the triangle
/// it is the twin of (`one_of_each`), so the place a ray meets on that
/// triangle reads the twin's lightmap at the same place.
fn twin_corners(
    mut values: Vec<[f32; 4]>,
    welded: &[[u32; 3]],
    facts: &[Facts],
    twins: &[Option<u32>],
) -> Vec<[f32; 4]> {
    for (stays, twin) in twins.iter().enumerate().filter_map(|(stays, twin)| Some((stays, (*twin)? as usize))) {
        let corner_of = |of: usize, corner: u32| welded[of].iter().position(|&other| other == corner);
        let uv: Vec<Vec2> = (welded[stays].iter())
            .filter_map(|corner| corner_of(twin, *corner).map(|at| facts[twin].uv[at]))
            .collect();
        if let [a, b, c] = uv[..] {
            values[TRI_VALUES * twin + 3] = [a.x, a.y, b.x, b.y];
            values[TRI_VALUES * twin + 4][0] = c.x;
            values[TRI_VALUES * twin + 4][1] = c.y;
        }
    }
    values
}

/// A field laid out as the shader reads it: each lightmap's new texels one
/// after the other, `w` 1 where a texel has a value.
fn flat(field: &Field) -> Vec<[f32; 4]> {
    field
        .iter()
        .flatten()
        .map(|value| value.map_or([0.0; 4], |v| four(v, 1.0)))
        .collect()
}

/// What a bake that stays open for its area keeps from one bake to the next
/// (`detail-bake --serve`). A bake of its own starts with nothing kept. The
/// next bake reuses each part whose inputs did not change, and makes again
/// each part that depends on the lights. What is kept is what a bake would
/// make again from the same inputs, so a kept bake writes the same files.
#[derive(Default)]
pub(crate) struct Kept {
    still: Option<Rc<Vec<Still>>>,
    gpu: Option<Rc<Gpu>>,
    scene: Option<Rc<Scene>>,
    /// The fingerprint of the files the scene was made from.
    pub(super) current: Option<Rc<kjk_game::bake_fingerprint::Current>>,
    buffers: Option<SceneBuffers>,
    pipeline: Option<(wgpu::BindGroupLayout, wgpu::ComputePipeline)>,
    /// The lamps' light of the last bake, for the same lights.
    lamps: Option<Rc<LampPart>>,
    /// The sun's and the sky's light of the last bake, for the same counted
    /// texels and the same triangles in the same groups with the same twins
    /// (`tri_key`). The sun's rays pass through the lamps' glass, and a
    /// bounce takes its light from the side of a triangle it meets.
    sun: Option<Rc<SunPart>>,
    /// Each texel's stored light and what it counts for in its room's
    /// level (`GpuOptions::weigh`), for the scene.
    stored: Option<Rc<(Vec<Vec3>, Vec<f32>)>>,
    /// The order in which the holes of a field fill, for the counted texels.
    rings: Option<(Vec<bool>, Rc<layers::Rings>)>,
    /// What the layers' passes and the smoothings on the graphics card share,
    /// for the counted texels.
    texels: Option<(Vec<bool>, Rc<layers::Texels>)>,
    /// The parts of a day that were written (`day`).
    day: day::KeptDay,
    /// What the suns of a day need of the last bake (`Before`).
    before: Option<Rc<Before>>,
    /// The counted texel nearest each probe's place, for the counted
    /// texels.
    nearest: Option<Nearest>,
    /// The acceleration structure and its bottom levels, for the triangles
    /// in their groups (`tlas_key`).
    tlas: Option<(Vec<u32>, Rc<SceneTlas>)>,
    /// The triangles' groups of the last bake.
    groups: Option<Rc<Groups>>,
    /// The groups, twins and sides that `SceneBuffers::tris` was written
    /// for (`tri_key`).
    tris_for: Option<Rc<Vec<u32>>>,
}

impl Kept {
    /// The order in which the holes of a field fill (`layers::Rings`), kept
    /// while the same texels count.
    fn rings(&mut self, maps: &[Stored], points: &[Point], counts: &[bool]) -> Rc<layers::Rings> {
        if let Some((kept_counts, rings)) = &self.rings
            && kept_counts.as_slice() == counts
        {
            return rings.clone();
        }
        let rings = Rc::new(layers::Rings::new(maps, points, counts));
        self.rings = Some((counts.to_vec(), rings.clone()));
        rings
    }
}

/// What the suns of a day take from the bake before them. When only suns of
/// the day have moved since, they start from here, and the bake's own sets,
/// the sky's and the lamps' stay as they are.
struct Before {
    /// All that the bake was made from but its day (`made_from`), and the
    /// folder it was written into.
    made_from: String,
    folder: std::path::PathBuf,
    counts: Rc<Vec<bool>>,
    vertex_counts: Rc<Vec<bool>>,
    sky_seen: Rc<day::SkySeen>,
    probe_scales: Vec<f32>,
    probe_refs: StoredRefs,
    vertex_stored: Vec<Option<usize>>,
    report: String,
}

/// All that a bake of a scene is made from but its day, as text. A module
/// whose files change is opened again, so they are not in it.
fn made_from(options: &GpuOptions, lights: &[Fitted], far: &[Fitted]) -> Result<String, String> {
    let options = GpuOptions { day: None, ..options.clone() };
    let levels: std::collections::BTreeMap<String, f32> = read_levels(options.levels.as_deref())?.into_iter().collect();
    Ok(format!("{options:?} {levels:?} {:?} {:?}", lights_key(lights), lights_key(far)))
}

/// The triangles in the groups that block rays alike (`Kept::groups`), and
/// the glass and the props that hold a light which they were grouped for.
struct Groups {
    of_glass: Vec<bool>,
    holders: Vec<usize>,
    /// How many triangles are a lamp's glass.
    glass: usize,
    /// The number in `Scene::facts` of each triangle of the acceleration
    /// structure, a group after the other.
    ids: Vec<u32>,
    /// Each group's triangles in `ids` and its ray mask.
    parts: Vec<(std::ops::Range<usize>, u8)>,
    tlas_key: Vec<u32>,
    tri_key: Rc<Vec<u32>>,
}

/// The acceleration structure and the bottom levels it was built from.
type SceneTlas = (wgpu::Tlas, Vec<BottomLevel>);

/// One bottom level of the acceleration structure: a group of triangles
/// that block rays alike.
struct BottomLevel {
    /// The triangles' corners.
    corners: wgpu::Buffer,
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    blas: wgpu::Blas,
    /// The number of the group's first triangle among the triangles that
    /// block rays (`ids`).
    first: u32,
    /// The group's ray mask, such as `BLOCKERS`.
    mask: u8,
}

impl Kept {
    /// Drops what the last bake's suns and sky gave. The scene, the
    /// acceleration structure and the lamps' part hold nothing of them.
    pub(crate) fn drop_sun(&mut self) {
        self.sun = None;
    }
}

/// The lamps' part of a bake (`Kept::lamps`): what the direct pass, the
/// lamps' bounces and the probes' gather of the lamps' light give.
struct LampPart {
    /// Every number of every light, as bits.
    lights: Vec<u32>,
    counts: Rc<Vec<bool>>,
    /// The texels that count as a bake without the placeables sees them
    /// (`Params::first_run`), where the bake works out its levels.
    first_run_counts: Option<Rc<Vec<bool>>>,
    vertex_counts: Rc<Vec<bool>>,
    direct_dir: Rc<Vec<Vec3>>,
    direct_light: Rc<Vec<Vec3>>,
    probe_direct: Rc<Vec<Vec3>>,
    unshadowed: Rc<Vec<Vec3>>,
    kinds: Option<Rc<Vec<[u8; 3]>>>,
    bounce_a: Rc<Vec<Vec3>>,
    bounce_b: Rc<Vec<Vec3>>,
    bounce_dir: Rc<Vec<Vec3>>,
    probe_bounce_lamps: Rc<Vec<Vec3>>,
}

/// The sun's and the sky's part of a bake (`Kept::sun`).
struct SunPart {
    counts: Rc<Vec<bool>>,
    tris: Rc<Vec<u32>>,
    sky_light: Rc<Vec<Vec3>>,
    sun_light: Rc<Vec<Vec3>>,
    /// The suns' direct light on each texel, which `sun_light` holds.
    sun_direct: Rc<Vec<Vec3>>,
    sun_bounce_dir: Rc<Vec<Vec3>>,
    sunlit: Option<Rc<Vec<f32>>>,
    sky_dir_weighted: Rc<Vec<Vec3>>,
    probe_sky: Rc<Vec<Vec3>>,
    probe_sun: Rc<Vec<Vec3>>,
    probe_sun2: Rc<Vec<Vec3>>,
    sun_of_probes: Option<(Vec3, Vec3)>,
    sun2_of_probes: Option<(Vec3, Vec3)>,
    /// What the sky's rays gave, for a day (`GpuOptions::day`).
    sky_seen: Option<Rc<day::SkySeen>>,
}

/// Every number of every light in `lights`, as bits, so that two bakes can
/// tell whether their lights are the same.
fn lights_key(lights: &[Fitted]) -> Vec<u32> {
    (lights.iter())
        .flat_map(|light| {
            [light.at, light.colour, light.way, light.aim]
                .into_iter()
                .flat_map(|v| v.to_array())
                .chain([light.radius, light.half, light.cone])
        })
        .map(f32::to_bits)
        .collect()

}

/// The area's surfaces, texels, probes and places, which do not depend on
/// the lights, as long as the same placeables block rays and the rays'
/// box is the same.
struct Scene {
    /// The placeables that block rays, by their number among the area's
    /// instances, and the lamps the game switches on, whose meshes glow.
    occluders: Vec<usize>,
    switched: Vec<((String, usize), u32)>,
    /// The box round the texels (`claims_box`), and the rays' box.
    texel_box: (Vec3, Vec3),
    reach: (Vec3, Vec3),
    maps: Vec<Stored>,
    surfaces: Vec<super::Corners>,
    facts: Vec<super::Facts>,
    unwalked: Vec<String>,
    names: Vec<String>,
    grass: usize,
    props: Vec<(String, Vec3, Vec3)>,
    points: Vec<Point>,
    probes: Vec<(String, Vec3)>,
    vertices: Vertices,
    probe_first: usize,
    probe_range: (usize, usize),
    probe_at: Vec<Vec3>,
    probe_maps: Vec<Option<usize>>,
    /// The rooms that do not draw the floor they are walked on
    /// (`floorless_rooms`).
    floorless: std::collections::BTreeSet<String>,
}

impl Scene {
    /// How many places the direct pass works on.
    fn places(&self) -> usize {
        self.probe_first + self.probe_range.1
    }

    /// A place of the direct pass: the texels come first, then the
    /// triangles' middles, the probes' places and the vertices'.
    fn place(&self, index: usize) -> Place {
        if let Some(point) = self.points.get(index) {
            return Place {
                at: point.at,
                normal: point.normal,
                shading: point.shading(),
                side: point.size / self.maps[point.map()].scale as f32,
            };
        }
        let (at, normal) = if index < self.probe_first {
            let triangle = index - self.points.len();
            let normal = self.facts[triangle].normal;
            (self.surfaces[triangle].iter().sum::<Vec3>() / 3.0 + normal * LIFT, normal)
        } else {
            let number = index - self.probe_first;
            match number.checked_sub(6 * self.probes.len()) {
                None => (self.probe_at[number], PROBE_AXES[number % 6]),
                Some(vertex) => self.vertices.places[vertex],
            }
        };
        Place { at, normal, shading: Some(normal), side: 0.0 }
    }
}

/// The graphics card's buffers of a scene that keep their size from one
/// bake to the next.
#[derive(Clone)]
struct SceneBuffers {
    results: wgpu::Buffer,
    tris: wgpu::Buffer,
    places: wgpu::Buffer,
    wall: wgpu::Buffer,
    maps: wgpu::Buffer,
    tri_light: wgpu::Buffer,
}

/// The area's surfaces, texels, probes and places (`Scene`).
fn make_scene(
    (reader, resolver, level_data): (&mut Reader, &Resolver, &kjk_game::level_data::LevelData),
    area: &AreaIr,
    options: &GpuOptions,
    (still, occluders, occluder_numbers): (&[Still], &[&Still], Vec<usize>),
    lights: &[Fitted],
    binding_most: usize,
) -> Result<Scene, String> {
    let Texels {
        maps,
        surfaces,
        facts,
        claims,
        unwalked,
        names,
        grass,
        props,
    } = texels(
        reader,
        resolver,
        level_data,
        area,
        options.sun.is_some() || options.every_room || !options.stored_backdrop,
        &options.sky_rooms,
        occluders,
        options.draft,
        binding_most,
    )?;
    let texel_box = claims_box(&claims);
    let reach = if options.probe.is_some() {
        bounds(&surfaces)
    } else {
        with_lights(texel_box, lights)
    };
    if std::env::var_os("KJK_BAKE_LAPS").is_some() {
        eprintln!(
            "{} triangles, bounds {:?}, the rays' box {reach:?}",
            surfaces.len(),
            bounds(&surfaces)
        );
    }
    let level = Level::new(&surfaces, reach);
    let points = points(claims, &level);
    if laps() {
        eprintln!("  {} points of {} bytes, with room for {}", points.len(), size_of::<Point>(), points.capacity());
    }
    // The probes' places, six to a probe, one facing each of `PROBE_AXES`.
    // They follow the triangles' middles, and every pass that lights them
    // runs over them alone (`run_from`).
    let probes = probe_places(reader, area, &level);
    let floorless = floorless_rooms(&probes, |at| {
        let (tri, _) = level.first_hit(at, -Vec3::Z, 3.0)?;
        Some(room_name(&maps[usize::from(facts[tri].map?)]))
    });
    // The triangles' middles come after the texels (`Scene::place`).
    let probe_first = points.len() + surfaces.len();
    // The vertices' places, one for each vertex of each mesh the bake may
    // light (`vertex_places`). They follow the probes' places, and every pass
    // that lights the probes lights them too.
    let vertices = if options.placeable_light {
        vertex_places(area, reader, still)
    } else {
        Vertices::default()
    };
    let probe_range = (probe_first, 6 * probes.len() + vertices.places.len());
    // Where each probe's place and each vertex stands, for the fill it takes
    // from the stored light beside it (`GpuOptions::fill_stored`).
    let probe_at: Vec<Vec3> = (probes.iter().flat_map(|(_, at)| [*at; 6]))
        .chain(vertices.places.iter().map(|(at, _)| *at))
        .collect();
    // Each place's lightmap, for its room's scale and how far it is under a
    // roof: six to a probe, then one to a vertex.
    let map_of_room = |room: &str| {
        maps.iter()
            .position(|map| !map.has_no_stored() && room_name(map).eq_ignore_ascii_case(room))
            .or_else(|| maps.iter().position(|map| room_name(map).eq_ignore_ascii_case(room)))
    };
    let floor_map = |at: Vec3| {
        level
            .first_hit(at, -Vec3::Z, 3.0)
            .and_then(|(tri, _)| facts[tri].map.map(usize::from))
    };
    let probe_maps: Vec<Option<usize>> = (probes.iter())
        .flat_map(|(room, at)| [map_of_room(room).or_else(|| floor_map(*at)); 6])
        .chain(
            vertices
                .rooms
                .iter()
                .zip(&vertices.places)
                .map(|(room, (at, _))| {
                    room.as_deref()
                        .and_then(map_of_room)
                        .or_else(|| floor_map(*at + Vec3::Z * 0.25))
                }),
        )
        .collect();

    Ok(Scene {
        occluders: occluder_numbers,
        switched: super::switched_now(),
        texel_box,
        reach,
        maps,
        surfaces,
        facts,
        unwalked,
        names,
        grass,
        props,
        points,
        probes,
        vertices,
        probe_first,
        probe_range,
        probe_at,
        probe_maps,
        floorless,
    })
}

/// Bakes one area of the module `module` from the fitted lights in `lights`
/// into `folder/a` and `folder/b` on the graphics card, reusing what `kept`
/// holds.
pub(super) fn bake_lights(
    (reader, resolver, level_data): (&mut Reader, &Resolver, &kjk_game::level_data::LevelData),
    (module, area): (&str, &AreaIr),
    (lights, far): (&[Fitted], &[Fitted]),
    options: &GpuOptions,
    folder: &Path,
    kept: &mut Kept,
) -> Result<String, String> {
    let started = Instant::now();
    let mut times: Vec<(String, f64)> = Vec::new();
    let mut last = Instant::now();
    GPU_NANOS.store(0, std::sync::atomic::Ordering::Relaxed);
    let mut lap = |name: String, times: &mut Vec<(String, f64)>| {
        if laps() {
            let card = GPU_NANOS.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / 1e9;
            eprintln!(
                "{name}: {:.3} seconds, of which the graphics card's timed passes took {card:.4}",
                last.elapsed().as_secs_f64()
            );
        }
        #[cfg(target_os = "macos")]
        if laps() && wgpu::hal::tally::on() {
            // What the graphics card holds (`KJK_GPU_TALLY`), the largest first.
            let mut held = wgpu::hal::tally::report();
            held.sort_by_key(|line| std::cmp::Reverse(line.bytes));
            let all: u64 = held.iter().map(|line| line.bytes).sum();
            let list: Vec<String> = (held.iter().take(16))
                .map(|line| format!("{} {:.0}", line.label, line.bytes as f64 / f64::from(1 << 20)))
                .collect();
            eprintln!("  the card holds {:.0} MB after {name}: {}", all as f64 / f64::from(1 << 20), list.join(", "));
        }
        times.push((name, last.elapsed().as_secs_f64()));
        last = Instant::now();
    };
    // The placeables with a mesh the bake may light. Those that hold a
    // fitted light within `LAMP_CLEAR` of their box block no ray: a lamp's
    // own housing would shut in the light the game fitted to it. These lights
    // are the placeable's own (`own_lights`). Its vertices take them as if
    // they stood no nearer than `OWN_LIGHT_LEAST` (`OWN_LIGHT` in
    // `gpu.wgsl`), and its own meshes shade them (`own_seen`). Without the
    // shade, the light fitted to a terminal's screen in danm13 lit the whole
    // terminal a bright blue, even at a least distance of half a metre.
    // Without its own light at all, the glowing table of danm13 was darker
    // than on the probes (23 November 2026).
    let still = match &kept.still {
        Some(still) => still.clone(),
        None => {
            let still = Rc::new(if options.placeables {
                still_placeables(reader, (resolver, level_data), area)
            } else {
                Vec::new()
            });
            kept.still = Some(still.clone());
            still
        }
    };
    let own_lights: Vec<Vec<u32>> = (still.iter())
        .map(|still| {
            let corners: Vec<Vec3> = (still.model.ir.meshes.iter()).flat_map(|mesh| still.corners(mesh)).collect();
            let low = corners.iter().fold(Vec3::splat(f32::MAX), |low, p| low.min(*p)) - Vec3::splat(LAMP_CLEAR);
            let high = corners.iter().fold(Vec3::splat(f32::MIN), |high, p| high.max(*p)) + Vec3::splat(LAMP_CLEAR);
            (0..lights.len() as u32)
                .filter(|&k| lights[k as usize].at.cmpge(low).all() && lights[k as usize].at.cmple(high).all())
                .collect()
        })
        .collect();
    let occluders: Vec<&Still> = (still.iter().zip(&own_lights))
        .filter(|(_, own)| own.is_empty())
        .map(|(still, _)| still)
        .collect();
    // The card is opened before the texels are counted, because how many
    // fit depends on the most bytes it binds of one buffer.
    let gpu = match &kept.gpu {
        Some(gpu) => gpu.clone(),
        None => {
            let gpu = Rc::new(Gpu::open()?);
            kept.gpu = Some(gpu.clone());
            gpu
        }
    };
    lap("opening the graphics card".into(), &mut times);
    let occluder_numbers: Vec<usize> = occluders.iter().map(|still| still.object).collect();
    let kept_scene = kept.scene.clone().filter(|scene| {
        options.probe.is_none()
            && scene.occluders == occluder_numbers
            && scene.switched == super::switched_now()
            && scene.reach == with_lights(scene.texel_box, lights)
    });
    if laps()
        && let Some(scene) = &kept.scene
        && kept_scene.is_none()
    {
        let mut why = Vec::new();
        if scene.occluders != occluder_numbers {
            why.push("other placeables block rays");
        }
        if scene.switched != super::switched_now() {
            why.push("other lamps are switched");
        }
        if scene.reach != with_lights(scene.texel_box, lights) {
            why.push("the rays reach another box");
        }
        if options.probe.is_some() {
            why.push("the bake prints a probe");
        }
        eprintln!("The scene is made again, because {}.", why.join(", and "));
    }
    let scene = match kept_scene {
        Some(scene) => scene,
        None => {
            let scene = Rc::new(make_scene(
                (reader, resolver, level_data),
                area,
                options,
                (&still, &occluders, occluder_numbers),
                lights,
                gpu.binding_most(),
            )?);
            // The fingerprint reads the rooms' models once more. After that
            // nothing does, and they take up to a gigabyte.
            let area_data = kjk_game::area_data::AreaData::load(level_data, module);
            kept.current = Some(Rc::new(kjk_game::bake_fingerprint::current_drawn(resolver, area, &area_data)));
            kjk_game::replacement::forget_built();
            kept.scene = Some(scene.clone());
            kept.buffers = None;
            kept.lamps = None;
            kept.sun = None;
            kept.stored = None;
            kept.rings = None;
            kept.texels = None;
            kept.day = day::KeptDay::default();
            kept.before = None;
            kept.nearest = None;
            kept.tlas = None;
            kept.groups = None;
            kept.tris_for = None;
            scene
        }
    };
    let Scene {
        maps,
        surfaces,
        facts,
        unwalked,
        names,
        props,
        points,
        probes,
        vertices,
        probe_at,
        probe_maps,
        floorless,
        ..
    } = &*scene;
    let (grass, probe_first, probe_range) = (scene.grass, scene.probe_first, scene.probe_range);
    // The CPU's own index of the triangles, for the few rays it casts.
    let level = Level::new(surfaces, scene.reach);
    let binding_most = gpu.binding_most();
    let grid = LightGrid::new(lights);
    lap("texels on the CPU".into(), &mut times);

    if let Some((at, radius)) = options.probe {
        probe(maps, facts, names, &level, points, lights, (at, radius));
    }

    let losses = losses(facts, &level, points, &grid);
    let level = options.sun_fit.then_some(level);
    lap("where the shadows take the light".into(), &mut times);
    let lamps = lamps(lights, surfaces, facts);
    lap("the lamps' glass".into(), &mut times);

    // The lamps' part of the last bake is kept for the same lights
    // (`Kept::lamps`). An edit that changes no light casts no ray of the
    // lamps, and the places' cells of the light grid, which only the lamps'
    // passes read, are not made again.
    let lamp_key = lights_key(lights);
    let lamp_kept = kept.lamps.clone().filter(|part| part.lights == lamp_key);
    // The light grid's cells that hold a place, each with its list of lights.
    // Cell 0 is empty. A vertex of a placeable that holds lights of its own
    // takes a cell of its own placeable, whose list marks those lights with
    // `OWN_LIGHT`.
    let vertex_first = probe_first + 6 * probes.len();
    let seen = own_seen(vertices, &still, &own_lights, lights);
    let mut cell_of: super::FastMap<(IVec3, usize, u32), u32> = super::FastMap::default();
    let mut cells: Vec<u32> = vec![0, 0];
    let mut cell_lights: Vec<u32> = Vec::new();
    let place_cells: Vec<u32> = (0..scene.places())
        .filter(|_| lamp_kept.is_none())
        .map(|index| {
            let key = (scene.place(index).at / LIGHT_CELL).floor().as_ivec3();
            let Some(listed) = grid.cells.get(&key) else {
                return 0;
            };
            let vertex = (index.checked_sub(vertex_first)).filter(|&k| !own_lights[vertices.owners[k]].is_empty());
            let owner = vertex.map(|k| vertices.owners[k]);
            let sees = vertex.map_or(0, |k| seen[k]);
            *cell_of.entry((key, owner.unwrap_or(usize::MAX), sees)).or_insert_with(|| {
                let start = cell_lights.len();
                let own: &[u32] = owner.map_or(&[], |owner| &own_lights[owner]);
                for &light in listed {
                    match own.iter().position(|&mine| mine == light) {
                        None => cell_lights.push(light),
                        Some(bit) if bit < 32 && sees & (1 << bit) != 0 => cell_lights.push(light | OWN_LIGHT),
                        Some(_) => {}
                    }
                }
                cells.extend([start as u32, (cell_lights.len() - start) as u32]);
                (cells.len() / 2 - 1) as u32
            })
        })
        .collect();

    // The buffers.
    // The props that hold a light: a lamp placed on a heater or in a
    // brazier. Such a prop casts no shadow of its own light, and the light
    // lights the floor round it (`LIGHT_ON_PROP`). Each holding prop is in
    // one of `HOLDER_GROUPS` groups of the acceleration structure, and a
    // light's shadow rays leave its prop's group out.
    let holder_of: Vec<Option<usize>> = (lights.iter())
        .map(|light| {
            (props.iter()).position(|(_, low, high)| {
                (light.at - light.at.clamp(*low, *high)).length() <= LIGHT_ON_PROP
            })
        })
        .collect();
    let mut holders: Vec<usize> = holder_of.iter().flatten().copied().collect();
    holders.sort_unstable();
    holders.dedup();
    let group_of = |prop: usize| holders.iter().position(|&held| held == prop).map(|k| k % HOLDER_GROUPS);
    if holders.len() > HOLDER_GROUPS {
        outln!(
            "  {} props hold a light, more than {HOLDER_GROUPS}: props of one group cast no shadow of each other's lights",
            holders.len()
        );
    }
    // Store the 8-bit holder mask as an exact integer float (`left_out as f32`)
    // rather than subnormal bit patterns that flush to zero on GPUs (finding 14).
    let light_values: Vec<[f32; 4]> = (lights.iter().zip(&holder_of))
        .flat_map(|(light, holder)| {
            let left_out = holder.and_then(group_of).map_or(0u32, |group| HOLDER_MASK << group);
            [
                four(light.at, light.radius),
                four(light.colour, light.half),
                four(light.way, light.cone),
                four(light.aim, left_out as f32),
            ]
        })
        .collect();
    let mut map_words: Vec<u32> = Vec::new();
    let mut field_size = 0usize;
    for map in maps.iter() {
        let (w, h) = (map.width * map.scale, map.height * map.scale);
        map_words.extend([field_size as u32, w as u32, h as u32, u32::from(map.clamp)]);
        field_size += w * h;
    }
    let wall_dirs: Vec<[f32; 4]> = directions(WALL_RAYS).iter().map(|d| four(*d, 0.0)).collect();
    // `fit_field` counted the texels and the triangles' middles. The grass's
    // lightmaps, the probes and the vertices come after it, so the largest
    // buffers are checked again here. A bake that does not fit ends with
    // this message, not with an error from wgpu.
    let largest = scene.places() * PLACE_SENT;
    if largest > binding_most {
        return Err(format!(
            "{}: the bake needs a buffer of {largest} bytes, and {} binds at most {binding_most} bytes of one buffer",
            area.resref, gpu.name
        ));
    }

    lap("buffers: the places' cells and the lights".into(), &mut times);
    // The acceleration structure: two bottom levels, each in its own
    // instance. The first holds the triangles that cast shadows, the second
    // the lamps' glass, which casts none on the lights (`lamps`). Bounce rays
    // meet both. `ids` gives each triangle's number in `facts`, and an
    // instance's custom data is where its triangles start in `ids`.
    let skylight: Vec<bool> = (facts.iter())
        .map(|fact| {
            let node = names[fact.mesh as usize].split(" (").next();
            options.skylights.iter().any(|name| node == Some(name.as_str()))
        })
        .collect();
    // The triangles' groups are kept while the same glass casts no shadow and
    // the same props hold a light (`Kept::groups`). Their facts for the
    // shader are then in its buffer already.
    let groups_kept = (kept.groups.clone()).filter(|groups| groups.of_glass == lamps.glass && groups.holders == holders);
    let (groups, tri_values) = match groups_kept {
        Some(groups) => (groups, None),
        None => {
            let (glass, solid): (Vec<u32>, Vec<u32>) =
                (0..surfaces.len() as u32).partition(|&t| lamps.glass[t as usize]);
            // The triangles of a prop that holds a light go in its group's instance
            // (`HOLDER_GROUPS`).
            let group_of_tri = |t: u32| {
                facts[t as usize]
                    .prop
                    .and_then(|prop| group_of(usize::from(prop)))
            };
            let blocking: Vec<u32> = solid.iter().copied().filter(|&t| group_of_tri(t).is_none()).collect();
            let held: Vec<Vec<u32>> = (0..HOLDER_GROUPS)
                .map(|group| solid.iter().copied().filter(|&t| group_of_tri(t) == Some(group)).collect())
                .collect();
            // Triangles that lie on each other in one group leave one of them in
            // the structure (`one_of_each`). Triangles of two groups are left as
            // they are, because each group's mask leaves it out of some rays.
            let mut twins: Vec<Option<u32>> = vec![None; facts.len()];
            let mut sides: Vec<u32> = (facts.iter()).map(|fact| if fact.placeable { 0 } else { MEASURED_FRONT }).collect();
            let before = blocking.len() + glass.len() + held.iter().map(Vec::len).sum::<usize>();
            let welded = welded_corners(surfaces);
            let blocking = one_of_each(&blocking, (&welded, facts), &mut twins, &mut sides);
            let glass = one_of_each(&glass, (&welded, facts), &mut twins, &mut sides);
            let held: Vec<Vec<u32>> = (held.iter())
                .map(|tris| one_of_each(tris, (&welded, facts), &mut twins, &mut sides))
                .collect();
            let left_out = before - blocking.len() - glass.len() - held.iter().map(Vec::len).sum::<usize>();
            if left_out > 0 {
                outln!(
                    "  {left_out} triangles lie on another and are left out of the acceleration structure. {} of them face the other way and are twins",
                    twins.iter().flatten().count()
                );
            }
            let see_through: std::collections::BTreeSet<&str> =
                (facts.iter()).filter(|fact| fact.solid.is_some()).map(|fact| names[fact.mesh as usize].as_str()).collect();
            if !see_through.is_empty() {
                outln!(
                    "  {} triangles block rays only where their texture is solid, in the meshes {}",
                    facts.iter().filter(|fact| fact.solid.is_some()).count(),
                    see_through.into_iter().collect::<Vec<_>>().join(", ")
                );
            }
            // Each triangle's facts as the shader reads them (`Tri`). A triangle
            // with a twin holds the twin's number plus one, and the twin's texture
            // coordinates are in the order of its own corners. The twin, the sides
            // and the solid cells are whole numbers, written as their bits.
            let tri_values: Vec<[f32; 4]> = (facts.iter().enumerate())
                .flat_map(|(number, fact)| {
                    let twin = twins[number].map_or(0, |twin| twin + 1);
                    [
                        four(fact.normal, fact.map.map_or(-1.0, f32::from)),
                        four(fact.albedo, if fact.solid.is_some() { 1.0 } else { 0.0 }),
                        four(fact.glow, if fact.placeable { 1.0 } else { 0.0 }),
                        [fact.uv[0].x, fact.uv[0].y, fact.uv[1].x, fact.uv[1].y],
                        [fact.uv[2].x, fact.uv[2].y, f32::from_bits(twin), f32::from_bits(sides[number])],
                        fact.solid.as_deref().copied().unwrap_or([0; 4]).map(f32::from_bits),
                    ]
                })
                .collect();
            let tri_values: Vec<[f32; 4]> = twin_corners(tri_values, &welded, facts, &twins);
            let mut ids = blocking.clone();
            let mut starts = vec![(0u32, 1u8)];
            starts.push((ids.len() as u32, 2u8));
            ids.extend(&glass);
            for (group, tris) in held.iter().enumerate() {
                starts.push((ids.len() as u32, (HOLDER_MASK << group) as u8));
                ids.extend(tris);
            }
            let ends: Vec<u32> = (starts.iter().skip(1).map(|(start, _)| *start)).chain([ids.len() as u32]).collect();
            let parts: Vec<(std::ops::Range<usize>, u8)> = (starts.into_iter().zip(ends))
                .map(|((start, mask), end)| (start as usize..end as usize, mask))
                .filter(|(part, _)| !part.is_empty())
                .collect();
            // The acceleration structure is kept while the same triangles block rays
            // in the same groups (`Kept::tlas`). On 401dxn, two structures built from
            // the same triangles did not meet the same triangle first where
            // triangles lie on each other, so a kept bake's counted texels and
            // shadows changed with each build.
            let tlas_key: Vec<u32> = (ids.iter().copied())
                .chain(parts.iter().flat_map(|(part, mask)| [part.start as u32, u32::from(*mask), part.len() as u32]))
                .collect();
            // The triangles in their groups with their twins and sides. A lamp edit
            // can change the lamps' glass or the props that hold a light, and so
            // the groups and the twins. The triangles' buffer and the sun's kept
            // part are for one such key.
            let tri_key: Rc<Vec<u32>> = Rc::new(
                (tlas_key.iter().copied())
                    .chain(twins.iter().map(|twin| twin.map_or(0, |twin| twin + 1)))
                    .chain(sides.iter().copied())
                    .collect(),
            );
            let groups = Rc::new(Groups {
                of_glass: lamps.glass.clone(),
                holders: holders.clone(),
                glass: glass.len(),
                ids,
                parts,
                tlas_key,
                tri_key,
            });
            kept.groups = Some(groups.clone());
            (groups, Some(tri_values))
        }
    };
    let Groups { ids, parts, tlas_key, tri_key, .. } = &*groups;
    let kept_tlas = kept.tlas.as_ref().filter(|(key, _)| key == tlas_key).map(|(_, tlas)| tlas.clone());
    let tlas = match kept_tlas {
        Some(tlas) => tlas,
        None => {
            let built: Vec<BottomLevel> = parts
                .iter()
                .map(|(part, mask)| {
                    let corners: Vec<u8> = (ids[part.clone()].iter())
                        .flat_map(|&t| surfaces[t as usize])
                        .flat_map(|corner| corner.to_array())
                        .flat_map(|value| value.to_le_bytes())
                        .collect();
                    let buffer = gpu.buffer("detail_bake_corners", &corners, wgpu::BufferUsages::BLAS_INPUT);
                    let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                        vertex_format: wgpu::VertexFormat::Float32x3,
                        vertex_count: (part.len() * 3) as u32,
                        index_format: None,
                        index_count: None,
                        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                    };
                    let blas = gpu.device.create_blas(
                        &wgpu::CreateBlasDescriptor {
                            label: Some("detail_bake"),
                            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                        },
                        wgpu::BlasGeometrySizeDescriptors::Triangles {
                            descriptors: vec![size.clone()],
                        },
                    );
                    BottomLevel {
                        corners: buffer,
                        size,
                        blas,
                        first: part.start as u32,
                        mask: *mask,
                    }
                })
                .collect();
            let mut tlas = gpu.device.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some("detail_bake"),
                max_instances: built.len() as u32,
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            });
            for (slot, level) in built.iter().enumerate() {
                tlas[slot] = Some(wgpu::TlasInstance::new(
                    &level.blas,
                    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                    level.first,
                    level.mask,
                ));
            }
            let entries: Vec<wgpu::BlasBuildEntry> = (built.iter())
                .map(|level| wgpu::BlasBuildEntry {
                    blas: &level.blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size: &level.size,
                            vertex_buffer: &level.corners,
                            first_vertex: 0,
                            vertex_stride: 12,
                            index_buffer: None,
                            first_index: None,
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                })
                .collect();
            gpu.checked("building the acceleration structure", &[], |encoder| {
                encoder.build_acceleration_structures(&entries, [&tlas]);
            })?;
            // The build is done, so its input can go.
            built.iter().for_each(|level| level.corners.destroy());
            let tlas = Rc::new((tlas, built));
            kept.tlas = Some((tlas_key.clone(), tlas.clone()));
            tlas
        }
    };
    let tlas = &tlas.0;
    lap("buffers: the acceleration structure".into(), &mut times);

    // The buffers of the scene keep their size from one bake to the next
    // (`Kept`). Each place's cell of the light grid depends on the lights,
    // so those cells have a buffer of their own (`place_cell_buffer`), made
    // for each bake. wgpu fills a new buffer with zeros.
    let buffers = match &kept.buffers {
        Some(buffers) => buffers.clone(),
        None => {
            let blank = |label: &str, size: usize, usage: wgpu::BufferUsages| {
                gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size.max(16) as u64,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            let of_scene: &Scene = &scene;
            let buffers = SceneBuffers {
                places: gpu.filled("detail_bake_places", scene.places(), |index| -> [f32; PLACE_SENT / 4] {
                    let place = of_scene.place(index);
                    let ([x, y], [u, v]) = (folded(place.normal), place.shading.map_or([2.0; 2], folded));
                    [place.at.x, place.at.y, place.at.z, place.side, x, y, u, v]
                })?,
                results: blank(
                    "detail_bake_results",
                    scene.places().min(READ_PLACES) * PLACE_BYTES,
                    wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                ),
                tris: {
                    let values = tri_values.as_deref().unwrap_or(&[]);
                    gpu.filled("detail_bake_tris", values.len(), |number| values[number])?
                },
                wall: gpu.storage("detail_bake_wall_dirs", &float_bytes(&wall_dirs)),
                maps: gpu.storage("detail_bake_maps", &word_bytes(&map_words)),
                tri_light: blank("detail_bake_tri_light", facts.len() * 16, storage),
            };
            kept.buffers = Some(buffers.clone());
            kept.tris_for = Some(tri_key.clone());
            buffers
        }
    };
    if let Some(tri_values) = tri_values.as_deref().filter(|_| kept.tris_for.as_ref() != Some(tri_key)) {
        if laps() {
            eprintln!("The triangles' facts are written again, because their groups or their twins changed.");
        }
        gpu.fill(&buffers.tris, tri_values.len(), |number| tri_values[number])?;
        kept.tris_for = Some(tri_key.clone());
    }
    drop(tri_values);
    // An edit that keeps the lamps' part binds no cells, as no pass of the
    // lamps runs.
    let place_cell_buffer = gpu.storage("detail_bake_place_cells", &word_bytes(&place_cells));
    let SceneBuffers {
        results,
        tris,
        places: place_buffer,
        wall: wall_buffer,
        maps: map_buffer,
        tri_light,
    } = buffers;
    let light_buffer = gpu.storage("detail_bake_lights", &float_bytes(&light_values));
    let cell_buffer = gpu.storage("detail_bake_cells", &word_bytes(&cells));
    let cell_light_buffer = gpu.storage("detail_bake_cell_lights", &word_bytes(&cell_lights));
    let params = gpu.buffer(
        "detail_bake_params",
        &[0u8; 96],
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let lamp_buffer = gpu.storage("detail_bake_lamp_points", &float_bytes(&lamps.points));
    let id_buffer = gpu.storage("detail_bake_ids", &word_bytes(ids));

    lap("buffers: the scene's and the lights' buffers".into(), &mut times);
    // The pipeline is made once for each card (`Kept`).
    let (layout, pipeline) = match &kept.pipeline {
        Some(made) => made.clone(),
        None => {
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let mut layout_entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::AccelerationStructure {
                vertex_return: false,
            },
            count: None,
        }];
        layout_entries.extend((1..=5).map(|binding| storage(binding, true)));
        layout_entries.push(wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        layout_entries.extend([7, 8, 9, 12].map(|binding| storage(binding, true)));
        layout_entries.push(storage(13, false));
        layout_entries.extend((14..=15).map(|binding| storage(binding, true)));
        layout_entries.push(storage(16, false));
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("detail_bake"),
                entries: &layout_entries,
            });
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("detail_bake"),
                source: wgpu::ShaderSource::Wgsl(include_str!("gpu.wgsl").into()),
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("detail_bake"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let pipeline = gpu
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("detail_bake"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
            kept.pipeline = Some((layout.clone(), pipeline.clone()));
            (layout, pipeline)
        }
    };
    let bound: [(u32, &wgpu::Buffer); 14] = [
        (1, &tris),
        (2, &place_buffer),
        (3, &light_buffer),
        (4, &cell_buffer),
        (5, &cell_light_buffer),
        (6, &params),
        (7, &place_cell_buffer),
        (8, &wall_buffer),
        (9, &map_buffer),
        (12, &tri_light),
        (13, &results),
        (14, &lamp_buffer),
        (15, &id_buffer),
        (16, &gpu.counted),
    ];
    let mut group_entries = vec![wgpu::BindGroupEntry {
        binding: 0,
        resource: tlas.as_binding(),
    }];
    group_entries.extend(bound.iter().map(|(binding, buffer)| wgpu::BindGroupEntry {
        binding: *binding,
        resource: buffer.as_entire_binding(),
    }));
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("detail_bake"),
        layout: &layout,
        entries: &group_entries,
    });
    gpu.wait("making the compute pipeline")?;
    let passes = Passes {
        gpu: &gpu,
        layout,
        pipeline,
        group,
        params,
        window: std::cell::Cell::new(0),
        sky: options.sun.map_or([1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], |sun| sun.sky_shape()),
        first_run: if options.levels_of.is_some() { points.len() as u32 } else { 0 },
        tri_light,
        results,
    };
    lap("acceleration structure and buffers".into(), &mut times);

    // The texels as the layers' passes and the smoothings on the graphics
    // card read them, kept while the same texels count.
    let layer_texels = |kept: &mut Kept, counts: &[bool]| -> Rc<layers::Texels> {
        if let Some((kept_counts, texels)) = &kept.texels
            && kept_counts.as_slice() == counts
        {
            return texels.clone();
        }
        let rings = kept.rings(maps, points, counts);
        let texels = Rc::new(layers::Texels::new(
            (&gpu, &passes),
            (maps, points, counts, &rings),
            (&map_words, field_size),
            (&place_buffer, &map_buffer),
            probe_range.1,
        ));
        kept.texels = Some((counts.to_vec(), texels.clone()));
        texels
    };
    // The day's sets after a bake, from what it left (`Before`).
    let day_after = |before: &Before,
                     (day, sun): (&Day, &Sun),
                     lamps: Option<day::Lamps>,
                     texels: &layers::Texels,
                     rings: &layers::Rings,
                     kept_day: &mut day::KeptDay,
                     lap: &mut dyn FnMut(String)| {
        let baked = day::Baked {
            passes: &passes,
            scene: &scene,
            texels,
            counts: &before.counts,
            tris: tri_key,
            skylight: &skylight,
            sun,
            sky_seen: &before.sky_seen,
            options,
            files: day::Files {
                scene: &scene,
                counts: &before.counts,
                rings,
                probe_scales: &before.probe_scales,
                probe_refs: &before.probe_refs,
                vertex_counts: &before.vertex_counts,
                vertex_stored: &before.vertex_stored,
                area: &area.resref,
            },
        };
        day::bake(day, &baked, lamps, folder, kept_day, lap)
    };
    if let (Some(day), Some(sun), Some(before)) = (&options.day, &options.sun, kept.before.take())
        && before.folder == folder
        && folder.join("b").is_dir()
        && options.probe.is_none()
        && options.levels_of.as_ref().is_none_or(|levels_of| levels_of.out.is_none())
        && before.made_from == made_from(options, lights, far)?
        && kept.day.only_suns_missing(&before.counts, tri_key, sun, folder)
    {
        let texels = layer_texels(kept, &before.counts);
        let rings = kept.rings(maps, points, &before.counts);
        day_after(&before, (day, sun), None, &texels, &rings, &mut kept.day, &mut |name| lap(name, &mut times))?;
        let report = with_times(before.report.clone(), &times, started);
        kept.before = Some(before);
        return Ok(report);
    }
    // The vertices under a smaller placeable (`covered_vertices`).
    let covered = covered_vertices(vertices, &still, &own_lights);
    let (counts, vertex_counts, direct_dir, direct_light, probe_direct, unshadowed, kinds, first_run_counts) = match &lamp_kept {
        Some(part) => (
            part.counts.clone(),
            part.vertex_counts.clone(),
            part.direct_dir.clone(),
            part.direct_light.clone(),
            part.probe_direct.clone(),
            part.unshadowed.clone(),
            part.kinds.clone(),
            part.first_run_counts.clone(),
        ),
        None => {
            // The direct light, with shadows and without.
            let count = points.len();
            // Each place's light with shadows and whether it counts. The
            // texels alone also keep their light without shadows, the way of
            // their light, and whether they count without the placeables.
            let (mut shadowed, mut first_counts) = (Vec::with_capacity(scene.places()), Vec::with_capacity(scene.places()));
            let (mut open, mut direct_dir, mut first_run): (Vec<Vec3>, Vec<Vec3>, Vec<bool>) =
                (Vec::with_capacity(count), Vec::with_capacity(count), Vec::new());
            passes.read(
                MODE_DIRECT_SOFT,
                (0, scene.places()),
                (SAMPLES, 0, 1),
                (Vec3::Z, 0.0),
                |[lit, open, way, first]| {
                    (Vec3::from_slice(&lit), lit[3] > 0.5, Vec3::from_slice(&open), Vec3::from_slice(&way), first[0] > 0.5)
                },
                |read| {
                    for (lit, counts, without_shadows, way, first) in read {
                        shadowed.push(lit);
                        first_counts.push(counts);
                        if open.len() < count {
                            open.push(without_shadows);
                            direct_dir.push(way);
                            if options.levels_of.is_some() {
                                first_run.push(first);
                            }
                        }
                    }
                },
            )?;
            let counts: Vec<bool> = first_counts[..count].to_vec();
            // The texels that count as a bake without the placeables sees
            // them, for the levels the bake works out (`Params::first_run`).
            let first_run_counts: Option<Vec<bool>> = options.levels_of.as_ref().map(|_| first_run);
            lap("direct light".into(), &mut times);
            // What each texel is, for the pictures of `KJK_BAKE_DEBUG`, before the
            // shadows are smoothed (`debug_pictures`).
            let kinds: Option<Vec<[u8; 3]>> = std::env::var_os("KJK_BAKE_DEBUG").map(|_| {
                (0..count)
                    .map(|i| texel_kind(&points[i], counts[i], open[i], shadowed[i]))
                    .collect()
            });
            // The probe's texels as the graphics card lit them, and the lamp places
            // of the lights that reach them most.
            if let Some((at, radius)) = options.probe {
                for (i, point) in points.iter().enumerate() {
                    if point.inside && point.at.distance(at) <= radius {
                        outln!(
                            "  gpu texel {} of {} at {:.3}, normal {:.2}: without shadows {:.3}, with shadows {:.3}, counts {}",
                            point.texel(),
                            maps[point.map()].name,
                            point.at,
                            point.normal,
                            luma(open[i]),
                            luma(shadowed[i]),
                            counts[i]
                        );
                    }
                }
            }
            let texels = layer_texels(kept, &counts);
            smooth_shadows(&texels, &counts, &mut shadowed, &open)?;
            lap("smoothing the shadows".into(), &mut times);
            let direct_light: Vec<Vec3> = shadowed[..count].iter().map(|sum| direct(*sum)).collect();
            let probe_direct: Vec<Vec3> = (shadowed[probe_first..probe_first + probe_range.1].iter())
                .map(|sum| direct(*sum))
                .collect();
            // Whether each vertex's place counts: a place inside a wall or under the
            // floor takes the light of its neighbours (`fill_vertices`).
            // A vertex under a smaller placeable that rests on its own does not count
            // either (`covered_vertices`).
            let vertex_counts: Vec<bool> = (0..vertices.places.len())
                .map(|k| first_counts[probe_first + 6 * probes.len() + k] && !covered[k])
                .collect();
            let unshadowed: Vec<Vec3> = open[..count].iter().map(|sum| direct(*sum)).collect();
            let tri_direct: Vec<[f32; 4]> = shadowed[count..probe_first]
                .iter()
                .map(|sum| four(direct(*sum), 1.0))
                .collect();
            gpu.queue
                .write_buffer(&passes.tri_light, 0, &float_bytes(&tri_direct));

            (
                Rc::new(counts),
                Rc::new(vertex_counts),
                Rc::new(direct_dir),
                Rc::new(direct_light),
                Rc::new(probe_direct),
                Rc::new(unshadowed),
                kinds.map(Rc::new),
                first_run_counts.map(Rc::new),
            )
        }
    };
    let count = points.len();
    let texels = layer_texels(kept, &counts);
    let smoothed = |values: &[Vec3]| texels.smoothed(values, layers::Reach::Bounces);
    // The sun's part of the last bake is kept for the same counted texels and
    // the same triangles (`Kept::sun`). A lamp's edit that changes neither
    // casts no ray of the sun or the sky.
    let sun_kept = (kept.sun.clone())
        .filter(|part| part.counts == counts && part.tris == *tri_key && (options.day.is_none() || part.sky_seen.is_some()));

    // The sun's and the sky's light on each texel, for `b` alone. It is
    // nothing in an area without a sun. It is kept apart from the lamps'
    // light, because a room's scale is for its lamps and not for the sun.
    // `high` takes the high part of the sky's rays, its light and its way,
    // for a bake of a day.
    let sun_and_sky = |toward: Vec3,
                       (samples, rays): (u32, u32),
                       width: f32,
                       mut high: Option<&mut Vec<(f32, Vec3)>>|
     -> Result<(Vec<[f32; 2]>, Vec<Vec3>), String> {
        let (mut seen, mut ways) = (Vec::with_capacity(count), Vec::with_capacity(count));
        passes.read(
            MODE_SKY,
            (0, count),
            (samples, rays, 20),
            (toward, width),
            |[seen, way, high, _]| ([seen[0], seen[1]], Vec3::from_slice(&way), (seen[2], Vec3::from_slice(&high))),
            |read| {
                for (share, way, of_high) in read {
                    seen.push(share);
                    ways.push(way);
                    if let Some(high) = &mut high {
                        high.push(of_high);
                    }
                }
            },
        )?;
        Ok((seen, ways))
    };
    // The share of the area's suns that reaches each texel, for the alpha of
    // set `b`. The pass gives a sun's share times how squarely the texel
    // faces it, so that is divided out. The owner walked Anchorhead on 19
    // November 2026 and said: "characters are casting shadows in the shade.
    // not sure if that is correct, should they really do that? what light
    // are they blocking?". The game's shadows read the share and take none
    // of a sun's light where the sun does not reach.
    let reached = |seen: &[[f32; 2]], toward: Vec3| -> Vec<f32> {
        (0..count)
            .map(|i| {
                let facing = points[i].shading().unwrap_or(points[i].normal).dot(toward);
                if facing > 1e-3 { (seen[i][0] / facing).clamp(0.0, 1.0) } else { 0.0 }
            })
            .collect()
    };
    // The sun's and the sky's light on the probes' places.
    // The third number is the high part of the sky's.
    let probe_sun_and_sky = |toward: Vec3, samples: u32, rays: u32, width: f32| -> Result<Vec<[f32; 3]>, String> {
        let mut shares = Vec::with_capacity(probe_range.1);
        passes.read(
            MODE_SKY,
            probe_range,
            (samples, rays, 21),
            (toward, width),
            |[seen, ..]| [seen[0], seen[1], seen[2]],
            |read| shares.extend(read),
        )?;
        Ok(shares)
    };
    let mut probe_sky = Rc::new(vec![Vec3::ZERO; probe_range.1]);
    // The direct sun light on each probe's place, which `probe_sky` holds,
    // and each sun's way and linear colour. `write_probes_sun` and
    // `write_probes_hybrid` write them for live direct sun shading.
    let mut probe_sun = Rc::new(vec![Vec3::ZERO; probe_range.1]);
    let mut probe_sun2 = Rc::new(vec![Vec3::ZERO; probe_range.1]);
    let mut sun_of_probes: Option<(Vec3, Vec3)> = None;
    let mut sun2_of_probes: Option<(Vec3, Vec3)> = None;
    let mut sunlit: Option<Rc<Vec<f32>>> = None;
    let mut sky_seen: Option<Rc<day::SkySeen>> = None;
    let mut sky_dir_weighted = Rc::new(vec![Vec3::ZERO; count]);
    if let Some(part) = &sun_kept {
        probe_sky = part.probe_sky.clone();
        probe_sun = part.probe_sun.clone();
        probe_sun2 = part.probe_sun2.clone();
        sun_of_probes = part.sun_of_probes;
        sun2_of_probes = part.sun2_of_probes;
        sunlit = part.sunlit.clone();
        sky_seen = part.sky_seen.clone();
        sky_dir_weighted = part.sky_dir_weighted.clone();
    }
    let mut sun_direct = Rc::new(vec![Vec3::ZERO; count]);
    let sky_light: Rc<Vec<Vec3>> = match (&options.sun, &sun_kept) {
        (_, Some(part)) => {
            sun_direct = part.sun_direct.clone();
            part.sky_light.clone()
        }
        (Some(sun), None) => {
            let (sun_rays, width) = sun.width.map_or((SUN_RAYS, 0.0), |width| (SHARP_SUN_RAYS, width));
            let mut high = options.day.is_some().then(|| Vec::with_capacity(count));
            let (seen, sky_dirs) = sun_and_sky(sun.toward, (sun_rays, SKY_RAYS), width, high.as_mut())?;
            let mut shares = reached(&seen, sun.toward);
            // Nothing else holds these yet, so they are written in place.
            let sky_dir_weighted = Rc::make_mut(&mut sky_dir_weighted);
            let (of_sun, of_sky) = (sun.colour.powf(GAMMA), sun.sky.powf(GAMMA));
            for (dir, [sun_seen, _]) in sky_dir_weighted.iter_mut().zip(&seen) {
                *dir += sun.toward * (*sun_seen * luma(of_sun));
            }
            // The second sun's light on each texel.
            let of_second: Vec<Vec3> = match sun.second {
                Some((toward, colour)) => {
                    let (seen, _) = sun_and_sky(toward, (sun_rays, 0), width, None)?;
                    let of_sec = colour.powf(GAMMA);
                    for (i, (share, second)) in shares.iter_mut().zip(reached(&seen, toward)).enumerate() {
                        *share = (*share + second) / 2.0;
                        sky_dir_weighted[i] += toward * (seen[i][0] * luma(of_sec));
                    }
                    seen.iter().map(|[sun, _]| of_sec * *sun).collect()
                }
                None => vec![Vec3::ZERO; count],
            };
            sunlit = Some(Rc::new(shares));
            // The sky's light changes slowly over a surface, so the noise
            // of its random rays is smoothed away.
            let sky = smoothed(&seen.iter().map(|[_, sky]| Vec3::splat(*sky)).collect::<Vec<_>>())?;
            for (dir, sky_dir) in sky_dir_weighted.iter_mut().zip(&sky_dirs) {
                *dir += *sky_dir * luma(of_sky);
            }
            let probes_seen = if probe_range.1 > 0 {
                probe_sun_and_sky(sun.toward, sun_rays, SKY_RAYS, width)?
            } else {
                Vec::new()
            };
            // The share of each room's upward texels that lie under the open
            // sky, and from it how far the room is under a roof.
            let (rooms, room_of_map) = room_numbers(maps);
            let mut counted_floors: Vec<Option<(f32, f32)>> = vec![None; rooms.len()];
            for i in (0..count).filter(|&i| {
                points[i].inside && counts[i] && points[i].normal.z > 0.5 && maps[points[i].map()].prop.is_none()
            }) {
                let floor = counted_floors[room_of_map[points[i].map()]].get_or_insert_default();
                floor.0 += 1.0;
                if sky[i].x > OPENING_TO {
                    floor.1 += 1.0;
                }
            }
            let mut floors: HashMap<String, (f32, f32)> = (rooms.iter().zip(&counted_floors))
                .filter_map(|(room, floor)| floor.map(|floor| (room.clone(), floor)))
                .collect();
            // A room whose floor another room draws has no floor texels of
            // its own, so its probes are counted, which stand over its
            // walkable floor. Without this, an open street whose ground had
            // moved to another room's model was lit as a hall.
            for room in floorless {
                let mut floor = (0.0, 0.0);
                for (k, _) in probes.iter().enumerate().filter(|(_, (of, _))| of == room) {
                    floor.0 += 1.0;
                    if probes_seen[6 * k + FROM_ABOVE][1] > OPENING_TO {
                        floor.1 += 1.0;
                    }
                }
                outln!(
                    "  {room} draws no floor of its own: {:.3} of its walkable floor is under the open sky",
                    floor.1 / floor.0
                );
                floors.insert(room.clone(), floor);
            }
            // How far a room is under a roof, from 0 to 1.
            let under_roof = |room: &str| {
                let (all, open) = floors.get(room).copied().unwrap_or((0.0, 0.0));
                let share = ((open / all.max(1.0) - ROOFED_FROM) / (ROOFED_TO - ROOFED_FROM)).clamp(0.0, 1.0);
                if options.open_sky { 0.0 } else { 1.0 - share * share * (3.0 - 2.0 * share) }
            };
            let roofed: Vec<f32> = maps.iter().map(|map| under_roof(&room_name(map))).collect();
            let mut listed: Vec<(String, f32, f32)> = (maps.iter().zip(&roofed))
                .map(|(map, roofed)| {
                    let name = room_name(map);
                    let (all, open) = floors.get(&name).copied().unwrap_or((0.0, 0.0));
                    (name, open / all.max(1.0), *roofed)
                })
                .collect();
            listed.sort_by(|a, b| a.0.cmp(&b.0));
            listed.dedup_by(|a, b| a.0 == b.0);
            outln!("  each room: the share of its upward texels under the open sky, and how far it is under a roof");
            for (name, share, roofed) in listed {
                outln!("    {name}: {share:.3}, {roofed:.2}");
            }
            // A skylight's own texels show the light that falls on it from
            // above. A texel is a skylight's when it lies on one of its
            // triangles and faces the triangle's way.
            let on_skylight = sun.on_level_ground();
            let panes: Vec<usize> = (0..facts.len()).filter(|&t| skylight[t]).collect();
            let pane_maps: std::collections::HashSet<usize> = panes.iter().filter_map(|&t| facts[t].map.map(usize::from)).collect();
            let mut probe_roofs = vec![0.0f32; probe_range.1];
            if probe_range.1 > 0 {
                let seen = &probes_seen;
                let (probe_sky, probe_sun, probe_sun2) =
                    (Rc::make_mut(&mut probe_sky), Rc::make_mut(&mut probe_sun), Rc::make_mut(&mut probe_sun2));
                let second: Vec<Vec3> = match sun.second {
                    Some((toward, colour)) => {
                        let of_second_sun = colour.powf(GAMMA);
                        sun2_of_probes = Some((toward, of_second_sun));
                        (probe_sun_and_sky(toward, sun_rays, 0, width)?.iter())
                            .map(|[sun, _, _]| of_second_sun * *sun)
                            .collect()
                    }
                    None => vec![Vec3::ZERO; probe_range.1],
                };
                let probe_sides = 6 * probes.len();
                for (j, light) in probe_sky.iter_mut().enumerate() {
                    let [sun_seen, sky_seen, _] = seen[j];
                    let roof = if options.open_sky {
                        0.0
                    } else if j < probe_sides && floorless.contains(&probes[j / 6].0) {
                        under_roof(&probes[j / 6].0)
                    } else if j < probe_sides {
                        let up_sky = seen[(j / 6) * 6 + FROM_ABOVE][1];
                        probe_maps[j].map_or(
                            if up_sky > OPENING_TO { 0.0 } else { 1.0 },
                            |map| roofed[map],
                        )
                    } else {
                        probe_maps[j].map_or(
                            if sky_seen > OPENING_TO { 0.0 } else { 1.0 },
                            |map| roofed[map],
                        )
                    };
                    probe_roofs[j] = roof;
                    let in_a_courtyard = of_sky * sky_seen;
                    let under_a_roof = on_skylight * (ROOF_GAIN * sky_seen).min(1.0);
                    *light = of_sun * sun_seen + second[j] + in_a_courtyard.lerp(under_a_roof, roof);
                    probe_sun[j] = of_sun * sun_seen;
                    probe_sun2[j] = second[j];
                }
                sun_of_probes = Some((sun.toward, of_sun));
            }
            let on_pane: Vec<bool> = (points.iter())
                .map(|point| {
                    pane_maps.contains(&point.map())
                        && panes.iter().any(|&t| {
                            facts[t].normal.dot(point.normal) > 0.9
                                && super::closest(surfaces[t], point.at).distance(point.at) < 4.0 * LIFT
                        })
                })
                .collect();
            let (light, direct): (Vec<Vec3>, Vec<Vec3>) = (0..count)
                .map(|i| {
                    let point = &points[i];
                    if on_pane[i] {
                        (on_skylight, Vec3::ZERO)
                    } else {
                        let in_a_courtyard = of_sky * sky[i].x;
                        let under_a_roof = on_skylight * (ROOF_GAIN * sky[i].x).min(1.0);
                        let direct = of_sun * seen[i][0] + of_second[i];
                        (direct + in_a_courtyard.lerp(under_a_roof, roofed[point.map()]), direct)
                    }
                })
                .unzip();
            sun_direct = Rc::new(direct);
            sky_seen = high.map(|high| {
                Rc::new(day::SkySeen::new(
                    points,
                    (&sky, &sky_dirs, high),
                    (&roofed, on_pane),
                    (&probes_seen, &probe_roofs),
                ))
            });
            lap("the sun and the sky".into(), &mut times);
            Rc::new(light)
        }
        (None, None) => Rc::new(vec![Vec3::ZERO; count]),
    };

    // The bounces of `lights`, each in its own layer from where it starts,
    // with random rays from `seed` on. A layer that takes the glow gathers
    // it with each bounce. Every layer's bounces come back, and the last
    // layer's ways and what the probes' places gather from it.
    let bounced = |lights: &[(&[Vec3], (Vec3, bool))],
                   (gain, bounces): (f32, usize),
                   (seed, probe_seed): (u32, u32),
                   lap: &mut dyn FnMut(usize)|
     -> Result<Bounced, String> {
        let layer = layers::LayerPasses::new(&texels, lights.len(), Some(gain))
            .ok_or("the graphics card has no room for the light's bounces")?;
        layer.lit_by(&lights.iter().map(|(_, by)| *by).collect::<Vec<_>>());
        for (number, (start, _)) in lights.iter().enumerate() {
            layer.start_from(number, start);
        }
        for pass in 0..bounces {
            layer.fields(&format!("the fields of bounce {}", pass + 1))?;
            layer.gather(&passes, (0, count), seed + pass as u32)?;
            layer.smooth(&format!("smoothing bounce {}", pass + 1))?;
            lap(pass + 1);
        }
        let last = lights.len() - 1;
        let ways = layer.noisy_ways(last)?;
        // The probes gather from the light as it stands after the last
        // bounce.
        let probes = if probe_range.1 > 0 {
            layer.fields("the probes' fields")?;
            layer.gather(&passes, probe_range, probe_seed)?;
            layer.gathered(probe_range.1)?.into_iter().skip(last).step_by(lights.len()).collect()
        } else {
            Vec::new()
        };
        layer.free_fields();
        let light = (0..lights.len()).map(|number| layer.bounced(number)).collect::<Result<_, _>>()?;
        Ok(Bounced { light, ways, probes })
    };
    // The lamps' bounces: set `a` without the glow, where it is baked, and
    // set `b` with it. The lamps' light on the probes is kept apart from
    // the direct light for `probes-hybrid.txt`.
    let (bounce_a, bounce_b, bounce_dir, probe_bounce_lamps) = if let Some(part) = &lamp_kept {
        (part.bounce_a.clone(), part.bounce_b.clone(), part.bounce_dir.clone(), part.probe_bounce_lamps.clone())
    } else {
        let glows: &[bool] = if options.b_only { &[true] } else { &[false, true] };
        let lights: Vec<(&[Vec3], (Vec3, bool))> = glows.iter().map(|&glow| (&direct_light[..], (Vec3::ZERO, glow))).collect();
        let mut made = bounced(&lights, (1.0, BOUNCES), (10, 40), &mut |pass| lap(format!("bounce {pass}"), &mut times))?;
        let bounce_b = made.light.pop().unwrap_or(Vec::new());
        let bounce_a = made.light.pop().unwrap_or(Vec::new());
        (Rc::new(bounce_a), Rc::new(bounce_b), Rc::new(made.ways), Rc::new(made.probes))
    };
    let probe_lamps: Vec<Vec3> = (0..probe_range.1)
        .map(|j| probe_direct[j] + probe_bounce_lamps[j])
        .collect();
    if lamp_kept.is_none() && options.day.is_none() {
        kept.lamps = Some(Rc::new(LampPart {
            lights: lamp_key,
            counts: counts.clone(),
            first_run_counts: first_run_counts.clone(),
            vertex_counts: vertex_counts.clone(),
            direct_dir: direct_dir.clone(),
            direct_light: direct_light.clone(),
            probe_direct: probe_direct.clone(),
            unshadowed: unshadowed.clone(),
            kinds: kinds.clone(),
            bounce_a: bounce_a.clone(),
            bounce_b: bounce_b.clone(),
            bounce_dir: bounce_dir.clone(),
            probe_bounce_lamps: probe_bounce_lamps.clone(),
        }));
    }
    let lamp_ways = added_to(direct_dir, bounce_dir);
    // The sun's and the sky's light with its own bounces.
    let mut sun_bounce_dir = Rc::new(vec![Vec3::ZERO; count]);
    let sun_light: Rc<Vec<Vec3>> = if let Some(part) = &sun_kept {
        sun_bounce_dir = part.sun_bounce_dir.clone();
        part.sun_light.clone()
    } else if let Some(sun) = &options.sun {
        // What a bounce ray takes from a skylight is the light that falls
        // on it from above, whatever its lightmap holds (`w` is 2). Any
        // other triangle without a lightmap gives nothing.
        let on_skylight = sun.on_level_ground();
        let tri_sun: Vec<[f32; 4]> =
            skylight.iter().map(|&skylight| four(Vec3::ZERO, if skylight { 2.0 } else { 1.0 })).collect();
        gpu.queue
            .write_buffer(&passes.tri_light, 0, &float_bytes(&tri_sun));
        // The glow was gathered with the lamps' light already.
        let mut made = bounced(
            &[(&sky_light[..], (on_skylight, false))],
            (options.sky_bounce_gain, options.sky_bounces.unwrap_or(BOUNCES)),
            (30, 42),
            &mut |pass| lap(format!("the sun's bounce {pass}"), &mut times),
        )?;
        sun_bounce_dir = Rc::new(made.ways);
        for (light, gathered) in Rc::make_mut(&mut probe_sky).iter_mut().zip(made.probes) {
            *light += gathered;
        }
        let mut from = made.light.pop().unwrap_or(Vec::new());
        from.iter_mut().zip(sky_light.iter()).for_each(|(light, start)| *light += *start);
        Rc::new(from)
    } else {
        sky_light.clone()
    };
    if sun_kept.is_none() && options.day.is_none() {
        kept.sun = Some(Rc::new(SunPart {
            counts: counts.clone(),
            tris: tri_key.clone(),
            sky_light: sky_light.clone(),
            sun_light: sun_light.clone(),
            sun_direct: sun_direct.clone(),
            sun_bounce_dir: sun_bounce_dir.clone(),
            sunlit: sunlit.clone(),
            sky_dir_weighted: sky_dir_weighted.clone(),
            probe_sky: probe_sky.clone(),
            probe_sun: probe_sun.clone(),
            probe_sun2: probe_sun2.clone(),
            sun_of_probes,
            sun2_of_probes,
            sky_seen: sky_seen.clone(),
        }));
    }
    let sun_ways = added_to(sky_dir_weighted, sun_bounce_dir);
    // An indirect bake keeps the suns' bounces, which started from their
    // direct light above, and leaves the direct light itself to the game.
    let sun_light: Rc<Vec<Vec3>> = if options.indirect_sun {
        Rc::new((sun_light.iter().zip(sun_direct.iter())).map(|(light, direct)| (*light - *direct).max(Vec3::ZERO)).collect())
    } else {
        sun_light
    };
    drop((sky_light, sun_direct));

    // Each texel's stored lightmap, read between texels as the GPU reads it.
    let stored_at = |point: &Point| {
        let map = &maps[point.map()];
        let w = map.width * map.scale;
        let uv = bevy::math::Vec2::new(
            ((point.texel() % w) as f32 + 0.5) / w as f32,
            ((point.texel() / w) as f32 + 0.5) / (map.height * map.scale) as f32,
        );
        let [r, g, b, _] = map.sample(uv);
        Vec3::new(r, g, b)
    };
    if options.sun_fit {
        // The ways to the sun under which the texels under the open sky are
        // bright where the stored lightmaps are bright. Only the one way is
        // taken from the stored lightmaps, for the area's entry in
        // `data/lights/bake.toml`.
        let open: Vec<usize> = {
            let (seen, _) = sun_and_sky(Vec3::Z, (0, SKY_RAYS), 0.0, None)?;
            (0..count)
                .filter(|&i| points[i].inside && counts[i] && seen[i][1] >= FIT_OPEN)
                .collect()
        };
        let stored: Vec<Vec3> = open.iter().map(|&i| stored_at(&points[i])).collect();
        let mean_stored = stored.iter().map(|c| luma(*c)).sum::<f32>() / open.len().max(1) as f32;
        let mut tried: Vec<(f32, Vec3, Vec3, Vec3)> = Vec::new();
        for elevation in (10..=80).step_by(10) {
            for turn in (0..360).step_by(15) {
                let (up, around) = ((elevation as f32).to_radians(), (turn as f32).to_radians());
                let toward = Vec3::new(up.cos() * around.cos(), up.cos() * around.sin(), up.sin());
                let (seen, _) = sun_and_sky(toward, (1, 0), 0.0, None)?;
                let mean_seen = open.iter().map(|&i| seen[i][0]).sum::<f32>() / open.len().max(1) as f32;
                let (mut both, mut of_seen, mut of_stored) = (0.0f32, 0.0f32, 0.0f32);
                let (mut lit, mut lit_texels, mut shaded, mut shaded_texels) = (Vec3::ZERO, 0, Vec3::ZERO, 0);
                for (k, &i) in open.iter().enumerate() {
                    let (a, b) = (seen[i][0] - mean_seen, luma(stored[k]) - mean_stored);
                    both += a * b;
                    of_seen += a * a;
                    of_stored += b * b;
                    if seen[i][0] > 0.5 {
                        lit += stored[k];
                        lit_texels += 1;
                    } else if seen[i][0] <= 0.0 {
                        shaded += stored[k];
                        shaded_texels += 1;
                    }
                }
                tried.push((
                    both / (of_seen * of_stored).sqrt().max(1e-9),
                    toward,
                    lit / lit_texels.max(1) as f32,
                    shaded / shaded_texels.max(1) as f32,
                ));
            }
        }
        tried.sort_by(|a, b| b.0.total_cmp(&a.0));
        outln!("  the sun's way over {} texels under the open sky, the best fits first", open.len());
        for (fit, toward, lit, shaded) in tried.iter().take(8) {
            outln!(
                "    toward {:.3} {:.3} {:.3}: fit {fit:.3}, stored colour in the sun {:.3} {:.3} {:.3}, out of it {:.3} {:.3} {:.3}",
                toward.x, toward.y, toward.z, lit.x, lit.y, lit.z, shaded.x, shaded.y, shaded.z
            );
        }
        // What stands between each room's floor and the sky: the meshes a
        // ray straight up from its upward texels meets first. A bright
        // ceiling that the stored lightmaps treat as a skylight shows here.
        let mut over: std::collections::BTreeMap<String, (usize, HashMap<String, usize>, f32)> = Default::default();
        for (number, i) in (0..count).filter(|&i| points[i].inside && counts[i]).enumerate() {
            if number % 16 != 0 || points[i].normal.z < 0.7 {
                continue;
            }
            let entry = over.entry(room_name(&maps[points[i].map()])).or_default();
            entry.0 += 1;
            entry.2 += luma(stored_at(&points[i]));
            let met = match level.as_ref().and_then(|level| level.first_hit(points[i].at, Vec3::Z, 400.0)) {
                Some((surface, _)) => names[facts[surface].mesh as usize].clone(),
                None => "the sky".to_string(),
            };
            *entry.1.entry(met).or_default() += 1;
        }
        outln!("  what is over each room's upward texels, with their mean stored level");
        for (room, (texels, met, stored)) in &over {
            let mut met: Vec<(&String, &usize)> = met.iter().collect();
            met.sort_by(|a, b| b.1.cmp(a.1));
            let listed: Vec<String> = (met.iter().take(5))
                .map(|(name, count)| format!("{name} {:.0}%", 100.0 * **count as f32 / *texels as f32))
                .collect();
            outln!("    {room}: {:.3}; {}", stored / *texels as f32, listed.join(", "));
        }
        lap("fitting the sun".into(), &mut times);
    }
    // Each texel's stored light, kept with the scene (`Kept::stored`).
    let stored_light = match &kept.stored {
        Some(stored) => stored.clone(),
        None => {
            let base: Vec<Vec3> = super::parallel(count, |i| (stored_at(&points[i]) / 2.0).powf(GAMMA));
            let lit_weights: Vec<f32> = if options.weigh {
                super::parallel(count, |i| luma(stored_at(&points[i])))
            } else {
                vec![1.0f32; count]
            };
            let stored = Rc::new((base, lit_weights));
            if options.day.is_none() {
                kept.stored = Some(stored.clone());
            }
            stored
        }
    };
    let (base, lit_weights) = (&stored_light.0, &stored_light.1);
    // Without set `a` its levels are not used, and the lamps' direct light
    // stands in for them.
    let added: Rc<Vec<Vec3>> = match options.b_only {
        true => direct_light.clone(),
        false => Rc::new((0..count).map(|i| direct_light[i] + bounce_a[i]).collect()),
    };
    let of_unshadowed = unshadowed;
    let unshadowed: &[Vec3] = &of_unshadowed;
    let shown_live: Vec<Vec3> = super::parallel(count, |i| stored_level(base[i] + unshadowed[i]));
    // A prop's or synthesized unlit room map's texels take their room's level
    // and do not count toward it.
    let counted: Vec<usize> = (0..count)
        .filter(|&i| points[i].inside && counts[i] && !maps[points[i].map()].has_no_stored())
        .collect();
    let mean = |values: &dyn Fn(usize) -> Vec3| {
        counted.iter().map(|&i| luma(values(i))).sum::<f32>() / counted.len().max(1) as f32
    };
    // What each texel counts for in its room's level (`GpuOptions::weigh`).
    let even_weights = vec![1.0f32; count];
    lap("levels: each texel's stored light".into(), &mut times);
    // `a`: each room's light from the lights scaled to the live look's level
    // in that room.
    let live_target = |texels: &[usize]| {
        texels.iter().map(|&i| luma(shown_live[i])).sum::<f32>() / texels.len() as f32
    };
    let rooms_a = room_levels(
        maps,
        points,
        (&counted, &even_weights),
        (base, &added),
        &live_target,
        (!options.b_only).then_some((ROOM_LEAST, ROOM_MOST)),
        &stored_level,
    );
    let shown_a: Vec<Vec3> = if options.b_only {
        Vec::new()
    } else {
        let added = &added[..];
        super::parallel(count, |i| stored_level(base[i] + added[i] * rooms_a.scale[points[i].map()]))
    };
    lap("levels: set a's room scales".into(), &mut times);
    // Each room's level in the game today: the mean of its stored
    // lightmaps over its counted texels, their colour, and its level where
    // it is lit (`original_levels`).
    let original = original_levels(maps, points, &counted, &stored_at);
    // `b`: the lamps alone. No texel of the stored lightmaps is copied into
    // it. Each room's scale still takes one number from them: the room's
    // target level comes from its stored level, and with `--weigh` each
    // texel counts in that level by its stored brightness (`lit_weights`).
    let lamps_alone: Vec<Vec3> = (0..count).map(|i| direct_light[i] + bounce_b[i]).collect();
    // `written_b` is what set `b` holds on disk, and `fills_b` is how much
    // of its stored light each room takes when the game loads it
    // (`GpuOptions::fill_stored`).
    //
    // `probe_light` and `probe_linear` are the probes' and the vertices'
    // light as the files hold it, after and before the curve. Where a place
    // takes its fill from the stored light, the files hold its light without
    // that fill, and `probe_stored` names the stored texel the game reads the
    // fill from when it loads the file.
    //
    // `lamps_b` is the lamps' part of all this for a day, at the rooms'
    // scales (`GpuOptions::day`).
    let (
        rooms_b,
        shown_b,
        written_b,
        fills_b,
        lamps_b,
        probe_light,
        probe_linear,
        probe_stored,
        probe_indirect_linear,
        probe_scales,
    ) = {
        // Each room's target is the live formula without its stored half:
        // the room's mean level of the lights alone, without shadows. One
        // factor for the whole area then raises those targets so that
        // their mean over the texels is `B_MEAN`.
        let without_stored = |texels: &[usize]| {
            texels.iter().map(|&i| luma(stored_level(unshadowed[i]))).sum::<f32>()
                / texels.len() as f32
        };
        let factor = B_MEAN / mean(&|i| stored_level(unshadowed[i])).max(1e-6);
        let mut stated = read_levels(options.levels.as_deref())?;
        if let Some(levels_of) = &options.levels_of {
            // The levels are measured over the texels that count without
            // the placeables, as in the measuring run of
            // `tools/light-kinds/rebake.sh`.
            let first_counted: Vec<usize> = match &first_run_counts {
                Some(first) => (0..count)
                    .filter(|&i| points[i].inside && first[i] && !maps[points[i].map()].has_no_stored())
                    .collect(),
                None => counted.clone(),
            };
            let first_original = original_levels(maps, points, &first_counted, &stored_at);
            let first_live: Vec<(String, f32)> = (texels_by_room(maps, points, &first_counted).into_iter())
                .map(|(room, texels)| (room, live_target(&texels)))
                .collect();
            let own = own_levels(levels_of, &first_original, &first_live);
            // Each area of the module adds its rooms to the one file, which
            // `bake_areas` empties before the first area.
            if let Some(path) = &levels_of.out {
                let mut text = match std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0) {
                    true => String::new(),
                    false => format!(
                        "# {} of the {} level of each room of module {}, and at most {}.\n",
                        levels_of.share,
                        levels_of.of,
                        module,
                        levels_of
                            .ceiling
                            .map_or_else(|| "none".to_string(), |most| most.to_string())
                    ),
                };
                for (room, level) in &own {
                    let _ = writeln!(text, "{room} {level:.4}");
                }
                use std::io::Write as _;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .and_then(|mut file| file.write_all(text.as_bytes()))
                    .map_err(|error| format!("{}: {error}", path.display()))?;
            }
            outln!("{}: {} room levels worked out in this bake", area.resref, own.len());
            stated.extend(own);
        }
        // The levels of the area's light file come before the --levels
        // file's (`fitted_lights::remaster_levels`). The light file is named
        // after the module, as the game and Studio read it: tat_m18aa's
        // only area is m18aa.
        let remastered = game_render::fitted_lights::remaster_levels(
            &kjk_game::area_data::AreaData::load(level_data, module),
        );
        if !remastered.is_empty() {
            outln!("{}: {} room levels from the light file", area.resref, remastered.len());
        }
        stated.extend(remastered);
        let room_of = |texels: &[usize]| texels.first().map(|&i| room_name(&maps[points[i].map()]));
        let b_most = options.most.unwrap_or(B_MOST);
        let b_target = |texels: &[usize]| {
            room_of(texels)
                .and_then(|room| stated.get(&room).copied())
                .unwrap_or_else(|| without_stored(texels) * factor)
        };
        let levels_to = |most: f32| {
            room_levels(
                maps,
                points,
                (&counted, lit_weights),
                (&sun_light, &lamps_alone),
                &b_target,
                Some((options.least.unwrap_or(B_LEAST), most)),
                &stored_level,
            )
        };
        let rooms = levels_to(b_most);
        // What the probes' lamps are scaled by, where the options give it a
        // most of its own (`GpuOptions::models_most`).
        let models = options.models_most.map(levels_to);
        lap("levels: set b's room scales".into(), &mut times);
        // Only rooms explicitly asking for `--fill-stored` take a stored-light fill;
        // otherwise linear 3-bounce GI and `--ambient-floor` preserve natural contrast.
        let texels_of_room = texels_by_room(maps, points, &counted);
        let mut pattern = vec![Vec3::ONE; if options.fill_stored { count } else { 0 }];
        let mut pattern_mean: HashMap<String, f32> = HashMap::new();
        if options.fill_stored {
            for (room, texels) in &texels_of_room {
                let stored: Vec<Vec3> = (texels.iter())
                    .map(|&i| stored_at(&points[i]).powf(GAMMA))
                    .collect();
                let mean = stored.iter().map(|s| luma(*s)).sum::<f32>() / texels.len() as f32;
                if mean > 1e-6 {
                    pattern_mean.insert(room.clone(), mean);
                    for (&i, s) in texels.iter().zip(&stored) {
                        pattern[i] = *s / mean;
                    }
                }
            }
        }
        let pattern_of = |i: usize| pattern.get(i).copied().unwrap_or(Vec3::ONE);
        let fill_most = 4.0f32;
        let mut even_of_room: HashMap<String, (f32, f32)> = HashMap::new();
        for room in &rooms.rooms {
            if !options.fill_stored || options.no_even || room.scale < b_most || room.after >= room.target {
                continue;
            }
            let (mut low, mut high) = (0.0f32, 1.0f32);
            for _ in 0..30 {
                let middle = 0.5 * (low + high);
                if luma(stored_level(Vec3::splat(middle))) < B_FILL_SHARE * room.target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            let mut fill = 0.5 * (low + high);
            let texels = &texels_of_room[&room.name];
            let weight = texels.iter().map(|&i| lit_weights[i]).sum::<f32>().max(1e-9);
            let mean_of = |fill: f32, scale: f32| {
                texels
                    .iter()
                    .map(|&i| {
                        lit_weights[i]
                            * luma(stored_level(sun_light[i] + lamps_alone[i] * scale + pattern_of(i) * fill))
                    })
                    .sum::<f32>()
                    / weight
            };
            let (mut low, mut high) = (0.0f32, b_most);
            for _ in 0..30 {
                let middle = 0.5 * (low + high);
                if mean_of(fill, middle) < room.target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            let scale = 0.5 * (low + high);
            if mean_of(fill, scale) < room.target - 1e-4 {
                let (mut low, mut high) = (fill, fill_most);
                for _ in 0..30 {
                    let middle = 0.5 * (low + high);
                    if mean_of(middle, scale) < room.target {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                fill = 0.5 * (low + high);
            }
            outln!(
                "    {} takes a stored fill of {fill:.4} (linear) and its lamps x{scale:.3}: its level is {:.4}",
                room.name,
                mean_of(fill, scale)
            );
            even_of_room.insert(room.name.clone(), (fill, scale));
        }
        let even: Vec<Option<(f32, f32)>> = (maps.iter())
            .map(|map| even_of_room.get(&room_name(map)).copied())
            .collect();
        let floor_lin = Vec3::splat(options.ambient_floor.max(0.0));
        // Each lightmap's fill. A room's fill is judged by the room's mean
        // level, and a room whose mean reaches its level can still hold a
        // lightmap far under its own stored level: in `m02ab_02d` the road
        // of lightmaps 2 and 3 came out black beside the rest of the room.
        // A room shows some share of its stored level, over the texels where
        // the stored lightmap shows light. A lightmap of the room that shows
        // less than `B_MAP_SHORT` of that share of its own stored level takes
        // more of its stored light, until it shows the room's share or the
        // most fill. The share is at most 1, so that no lightmap is lifted
        // past the stored light of the game's own.
        let mut fill_of_map: Vec<f32> = maps
            .iter()
            .zip(&even)
            .map(|(map, even)| {
                if map.unlit_room.is_some() {
                    0.0
                } else {
                    even.map_or(0.0, |(fill, _)| fill)
                }
            })
            .collect();
        if options.fill_stored && !options.no_even {
            for room in &rooms.rooms {
                if !pattern_mean.contains_key(&room.name) {
                    continue;
                }
                let lit: Vec<usize> = (texels_of_room[&room.name].iter().copied())
                    .filter(|&i| luma(stored_at(&points[i])) > B_MAP_LIT)
                    .collect();
                let mut by_map: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
                for &i in &lit {
                    by_map.entry(points[i].map()).or_default().push(i);
                }
                let mean_of = |group: &[usize], fill: f32| {
                    group
                        .iter()
                        .map(|&i| {
                            let scale = even[points[i].map()].map_or(rooms.scale[points[i].map()], |(_, scale)| scale);
                            luma(stored_level(sun_light[i] + lamps_alone[i] * scale + pattern_of(i) * fill))
                        })
                        .sum::<f32>()
                        / group.len() as f32
                };
                let stored_mean = |group: &[usize]| {
                    group.iter().map(|&i| luma(stored_at(&points[i]))).sum::<f32>() / group.len() as f32
                };
                if lit.is_empty() {
                    continue;
                }
                let room_fill = even_of_room.get(&room.name).map_or(0.0, |(fill, _)| *fill);
                let share = (mean_of(&lit, room_fill) / stored_mean(&lit)).min(1.0);
                for (map, group) in by_map {
                    let target = share * stored_mean(&group);
                    if mean_of(&group, room_fill) >= B_MAP_SHORT * target {
                        continue;
                    }
                    let (mut low, mut high) = (room_fill, fill_most);
                    for _ in 0..30 {
                        let middle = 0.5 * (low + high);
                        if mean_of(&group, middle) < target {
                            low = middle;
                        } else {
                            high = middle;
                        }
                    }
                    fill_of_map[map] = 0.5 * (low + high);
                    let n = group.len() as f32;
                    let at = group.iter().map(|&i| points[i].at).sum::<Vec3>() / n;
                    let facing = group.iter().map(|&i| points[i].normal).sum::<Vec3>().normalize_or_zero();
                    outln!(
                        "    {} takes a fill of {:.4} of its own, under the room's {room_fill:.4}: its level is {:.4} of {target:.4}; its {} texels lie around {:.2} {:.2} {:.2}, facing {:.2} {:.2} {:.2}",
                        maps[map].name,
                        fill_of_map[map],
                        mean_of(&group, fill_of_map[map]),
                        group.len(),
                        at.x, at.y, at.z, facing.x, facing.y, facing.z
                    );
                }
            }
        }
        let shown: Rc<Vec<Vec3>> = Rc::new((0..count)
            .map(|i| {
                let map = points[i].map();
                let scale = even[map].map_or(rooms.scale[map], |(_, scale)| scale);
                (sun_light[i] + lamps_alone[i] * scale + pattern_of(i) * fill_of_map[map]).max(floor_lin)
            })
            .collect());
        let mut fills: std::collections::BTreeMap<String, f32> = Default::default();
        for (map, name) in maps.iter().map(|map| &map.name).enumerate() {
            // A prop's or synthesized unlit room lightmap gets no stored light
            // when the game loads it, because the game's files hold no stored
            // lightmap of its name. It has no line in `fill.txt`.
            if maps[map].has_no_stored() {
                continue;
            }
            if even[map].is_none() && fill_of_map[map] <= 0.0 {
                continue;
            }
            if let Some(mean) = pattern_mean.get(&room_name(&maps[map])) {
                fills.insert(name.clone(), fill_of_map[map] / mean);
            }
        }
        // Without a fill the files hold what the rooms show.
        let written: Rc<Vec<Vec3>> = if fills.is_empty() { shown.clone() } else { Rc::new((0..count)
            .map(|i| {
                let map = points[i].map();
                if fills.contains_key(&maps[map].name) {
                    let scale = even[map].map_or(rooms.scale[map], |(_, scale)| scale);
                    (sun_light[i] + lamps_alone[i] * scale).max(floor_lin)
                } else {
                    shown[i]
                }
            })
            .collect()) };
        lap("levels: set b's fills".into(), &mut times);
        // Kept for the same counted texels (`Kept::nearest`).
        let nearest = match &kept.nearest {
            Some((kept_counts, nearest)) if *kept_counts == *counts => nearest.clone(),
            _ => {
                let nearest = Rc::new(nearest_texels(
                    maps,
                    points,
                    |i| points[i].inside && counts[i] && !maps[points[i].map()].has_no_stored(),
                    probe_at,
                    probe_maps,
                ));
                kept.nearest = Some((counts.to_vec(), nearest.clone()));
                nearest
            }
        };
        lap("levels: the texels nearest the probes".into(), &mut times);
        let probe_pattern = places_pattern(&pattern, &nearest, options.fill_stored);
        // A probe or a vertex takes the fill of the lightmap of the texel
        // nearest it. A place on lightmap 2 of a room then does not take the
        // fill of lightmap 0. A place with no texel near keeps the room's
        // first lightmap.
        let fill_maps: Vec<Option<usize>> = (0..probe_range.1)
            .map(|j| nearest[j].map(|i| points[i].map()).or(probe_maps[j]))
            .collect();
        // What the lamps are scaled by at a place: the room's scale. The
        // probes, which come before the vertices, have one of their own
        // where the options give it.
        let place_scale = |j: usize| {
            let Some(map) = probe_maps[j] else { return 1.0 };
            match &models {
                Some(models) if j < 6 * probes.len() => models.scale[map],
                _ => even[map].map_or(rooms.scale[map], |(_, scale)| scale),
            }
        };
        // Each probe's light as its room shows it: the sun and the sky, the
        // lamps at the room's scale, and the room's even light. The linear
        // light before the curve is kept for the live sun
        // (`write_probes_sun`).
        let probe_linear: Vec<Vec3> = (0..probe_range.1)
            .map(|j| {
                let fill = fill_maps[j].map_or(0.0, |map| fill_of_map[map]);
                let scale = place_scale(j);
                (probe_sky[j] + probe_lamps[j] * scale + probe_pattern[j] * fill).max(floor_lin)
            })
            .collect();
        let probe_light: Vec<Vec3> = probe_linear.iter().map(|light| stored_level(*light)).collect();
        // `KJK_VERTEX_PARTS=<placeable>`: each part of the light on that
        // placeable's vertices, by the way they face, against the texels
        // around it that face the same way.
        if let Some(name) = std::env::var_os("KJK_VERTEX_PARTS").and_then(|name| name.into_string().ok()) {
            let axis_of = |n: Vec3| -> usize {
                let a = n.abs();
                if a.z >= a.x && a.z >= a.y { if n.z > 0.0 { 4 } else { 5 } } else if a.x >= a.y { if n.x > 0.0 { 0 } else { 1 } } else if n.y > 0.0 { 2 } else { 3 }
            };
            let axes = ["+x", "-x", "+y", "-y", "+z", "-z"];
            let v3 = |v: Vec3| format!("{:.4} {:.4} {:.4}", v.x, v.y, v.z);
            for (owner, placeable) in still.iter().enumerate().filter(|(_, s)| name.split(',').any(|n| n == s.name)) {
                let mine: Vec<usize> = (0..vertices.places.len()).filter(|&k| vertices.owners[k] == owner && vertex_counts[k]).collect();
                let low = mine.iter().fold(Vec3::splat(f32::MAX), |low, &k| low.min(vertices.places[k].0));
                let high = mine.iter().fold(Vec3::splat(f32::MIN), |high, &k| high.max(vertices.places[k].0));
                outln!("  parts of {} at {} (the vertices that count): box {} to {}", placeable.name, v3(placeable.at), v3(low), v3(high));
                #[allow(clippy::needless_range_loop)]
                for axis in 0..6 {
                    let group: Vec<usize> = mine.iter().copied().filter(|&k| axis_of(vertices.places[k].1) == axis).collect();
                    if group.is_empty() {
                        continue;
                    }
                    let n = group.len() as f32;
                    let sum = |f: &dyn Fn(usize) -> Vec3| group.iter().map(|&k| f(6 * probes.len() + k)).sum::<Vec3>() / n;
                    let first = 6 * probes.len() + group[0];
                    let (fill_scale, room) = (probe_maps[first]).map_or(((0.0, 1.0), String::new()), |map| {
                        ((fill_maps[first].map_or(0.0, |fill_map| fill_of_map[fill_map]), even[map].map_or(rooms.scale[map], |(_, scale)| scale)), room_name(&maps[map]))
                    });
                    outln!(
                        "    vertices {} ({}), room {room}, fill {:.4}, scale {:.3}: direct {}, bounce {}, sky {}, fill part {}, linear {}, after the curve {}",
                        axes[axis], group.len(), fill_scale.0, fill_scale.1,
                        v3(sum(&|j| probe_direct[j] * fill_scale.1)), v3(sum(&|j| (probe_lamps[j] - probe_direct[j]) * fill_scale.1)), v3(sum(&|j| probe_sky[j])),
                        v3(sum(&|j| probe_pattern[j] * fill_scale.0)), v3(sum(&|j| probe_linear[j])), v3(sum(&|j| probe_light[j]))
                    );
                    for &k in group.iter().step_by((group.len() / 4).max(1)).take(4) {
                        let j = 6 * probes.len() + k;
                        let texel = nearest[j].map_or("none".to_string(), |i| {
                            format!("{} at {} facing {}, {:.2} m off, pattern {}", maps[points[i].map()].name, v3(points[i].at), v3(points[i].normal), points[i].at.distance(vertices.places[k].0), v3(pattern_of(i)))
                        });
                        outln!(
                            "      vertex at {}: direct {}, bounce {}, fill part {}, after the curve {}; nearest texel {texel}",
                            v3(vertices.places[k].0), v3(probe_direct[j] * fill_scale.1), v3((probe_lamps[j] - probe_direct[j]) * fill_scale.1), v3(probe_pattern[j] * fill_scale.0), v3(probe_light[j])
                        );
                    }
                }
                // The counted texels within a metre and a half of its box, by the way they face.
                let near: Vec<usize> = (counted.iter().copied())
                    .filter(|&i| points[i].at.clamp(low, high).distance(points[i].at) < 1.5)
                    .collect();
                #[allow(clippy::needless_range_loop)]
                for axis in 0..6 {
                    let group: Vec<usize> = near.iter().copied().filter(|&i| axis_of(points[i].normal) == axis).collect();
                    if group.is_empty() {
                        continue;
                    }
                    let n = group.len() as f32;
                    let sum = |f: &dyn Fn(usize) -> Vec3| group.iter().map(|&i| f(i)).sum::<Vec3>() / n;
                    let mut by_room: HashMap<String, usize> = HashMap::new();
                    for &i in &group {
                        *by_room.entry(room_name(&maps[points[i].map()])).or_default() += 1;
                    }
                    let fs = |i: usize| {
                        let map = points[i].map();
                        (fill_of_map[map], even[map].map_or(rooms.scale[map], |(_, scale)| scale))
                    };
                    outln!(
                        "    texels {} ({}, rooms {:?}): direct {}, bounce {}, sky {}, fill part {}, after the curve {}, stored {}",
                        axes[axis], group.len(), by_room,
                        v3(sum(&|i| direct_light[i] * fs(i).1)), v3(sum(&|i| bounce_b[i] * fs(i).1)), v3(sum(&|i| sun_light[i])),
                        v3(sum(&|i| pattern_of(i) * fs(i).0)), v3(sum(&|i| shown[i])), v3(sum(&|i| stored_at(&points[i])))
                    );
                }
            }
        }
        // The files hold nothing of the stored lightmaps here either. A
        // probe or a vertex whose room takes its fill from its stored light
        // is written without that fill, with the place of the stored texel
        // it was read from. The game reads that texel of the player's own
        // lightmap and adds the fill as it adds it to the room's texels
        // (`fill.txt`). Where the bake writes a floor (`floor.txt`), every
        // place with a texel near gets the reference, so that the game can
        // hold it to the floor as it holds the room's texels.
        let probe_stored: Vec<Option<usize>> = (0..probe_range.1)
            .map(|j| {
                let map = fill_maps[j]?;
                let filled = fills.contains_key(&maps[map].name);
                nearest[j].filter(|_| filled || options.floor.is_some())
            })
            .collect();
        let probe_linear: Vec<Vec3> = (0..probe_range.1)
            .map(|j| {
                let in_files = fill_maps[j].is_some_and(|map| fills.contains_key(&maps[map].name));
                if in_files && probe_stored[j].is_some() {
                    let scale = place_scale(j);
                    (probe_sky[j] + probe_lamps[j] * scale).max(floor_lin)
                } else {
                    probe_linear[j]
                }
            })
            .collect();
        let probe_light: Vec<Vec3> = probe_linear.iter().map(|light| stored_level(*light)).collect();
        let probe_indirect_linear: Vec<Vec3> = (0..6 * probes.len())
            .map(|j| {
                let in_files = fill_maps[j].is_some_and(|map| fills.contains_key(&maps[map].name));
                let fill = fill_maps[j].map_or(0.0, |map| fill_of_map[map]);
                let scale = place_scale(j);
                let indirect_sky = (probe_sky[j] - probe_sun[j] - probe_sun2[j]).max(Vec3::ZERO);
                let base_lin = indirect_sky + probe_bounce_lamps[j] * scale;
                if in_files && probe_stored[j].is_some() {
                    base_lin.max(floor_lin)
                } else {
                    (base_lin + probe_pattern[j] * fill).max(floor_lin)
                }
            })
            .collect();
        let probe_scales: Vec<f32> = (0..probes.len()).map(|k| place_scale(6 * k)).collect();
        let lamps_of_day = options.day.as_ref().map(|_| {
            let texel_scale = |i: usize| {
                let map = points[i].map();
                even[map].map_or(rooms.scale[map], |(_, scale)| scale)
            };
            let texel_fill = |i: usize| match fills.contains_key(&maps[points[i].map()].name) {
                true => Vec3::ZERO,
                false => pattern_of(i) * fill_of_map[points[i].map()],
            };
            let place_fill = |j: usize| {
                let in_files = fill_maps[j].is_some_and(|map| fills.contains_key(&maps[map].name));
                match in_files && probe_stored[j].is_some() {
                    true => Vec3::ZERO,
                    false => probe_pattern[j] * fill_maps[j].map_or(0.0, |map| fill_of_map[map]),
                }
            };
            day::Lamps {
                light: (0..count).map(|i| lamps_alone[i] * texel_scale(i) + texel_fill(i)).collect(),
                ways: (0..count).map(|i| lamp_ways[i] * rooms.scale[points[i].map()]).collect(),
                // The game draws the lamps live on a probe's people, so a
                // probe's file holds their bounces alone.
                places: (0..probe_range.1)
                    .map(|j| {
                        let lamps = if j < 6 * probes.len() { probe_bounce_lamps[j] } else { probe_lamps[j] };
                        lamps * place_scale(j) + place_fill(j)
                    })
                    .collect(),
            }
        });
        (
            rooms,
            shown,
            written,
            fills,
            lamps_of_day,
            probe_light,
            probe_linear,
            probe_stored,
            probe_indirect_linear,
            probe_scales,
        )
    };
    lap("levels".into(), &mut times);
    // The report's means are taken here, and then the light that no file
    // needs goes.
    let mean_abs = |a: &[Vec3], b: &[Vec3]| {
        counted
            .iter()
            .map(|&i| (luma(a[i]) - luma(b[i])).abs())
            .sum::<f32>()
            / counted.len().max(1) as f32
    };
    // A number of set `a`, or a note that it was not baked.
    let a_or_none = |number: &dyn Fn() -> f32| {
        if shown_a.is_empty() { "not baked".to_string() } else { format!("{:.4}", number()) }
    };
    let mut light_means = String::new();
    let _ = writeln!(
        light_means,
        "  mean stored level: live {:.4}, a {}, b {:.4}",
        mean(&|i| shown_live[i]),
        a_or_none(&|| mean(&|i| shown_a[i])),
        mean(&|i| shown_b[i])
    );
    let _ = writeln!(
        light_means,
        "  mean of the lights' added light (linear): without shadows {:.4}, with shadows {:.4}, a's bounces {}, b's bounces and glow {:.4}",
        mean(&|i| unshadowed[i]),
        mean(&|i| direct_light[i]),
        a_or_none(&|| mean(&|i| bounce_a[i])),
        mean(&|i| bounce_b[i])
    );
    let _ = writeln!(
        light_means,
        "  mean difference live to a {}, live to b {:.4}",
        a_or_none(&|| mean_abs(&shown_live, &shown_a)),
        mean_abs(&shown_live, &shown_b)
    );
    drop((shown_live, added, lamps_alone, direct_light, of_unshadowed, stored_light));
    drop((bounce_a, bounce_b, sun_light, lamp_kept, sun_kept));

    let raw_dir: Vec<Vec3> = (0..count)
        .map(|i| {
            let scale = rooms_b.scale[points[i].map()];
            lamp_ways[i] * scale + sun_ways[i]
        })
        .collect();
    drop((lamp_ways, sun_ways));
    let smoothed_dir = smoothed(&raw_dir)?;
    drop(raw_dir);
    lap("pictures: smoothing the light's ways".into(), &mut times);
    let (dir_vecs, dir_strengths) = main_ways(points, &smoothed_dir, &shown_b);
    drop(smoothed_dir);

    let rings = kept.rings(maps, points, &counts);
    let only_b = [("b", &written_b[..], false)];
    let both = [("a", &shown_a[..], true), ("b", &written_b[..], false)];
    write_sets(
        resolver,
        (maps, points, &counts, &rings),
        unwalked,
        folder,
        if options.b_only { &only_b[..] } else { &both[..] },
        (sunlit.as_ref().map(|sunlit| &sunlit[..]), Some((&dir_vecs[..], &dir_strengths[..]))),
        (options.stored_backdrop, options.b_only),
    )?;
    lap("pictures: writing sets a and b".into(), &mut times);
    // The props baked, beside both sets' lightmaps, so the game takes a
    // prop's lightmap only while the prop stands as it was baked
    // (`project_props::baked_lightmap`).
    for set in if options.b_only { &["b"][..] } else { &["a", "b"][..] } {
        let path = folder.join(set).join(kjk_game::project_props::BAKED_PROPS);
        let lines: Vec<&str> = (maps.iter())
            .filter_map(|map| map.prop.as_ref().map(|prop| prop.line.as_str()))
            .collect();
        if lines.is_empty() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let text = format!(
            "# The props this bake lit: each one's lightmap, place, yaw, scale and model.\n{}\n",
            lines.join("\n")
        );
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    // Synthesized unlit room lightmaps, listed in `unlit_maps.txt` so the
    // runtime verifies each room's digest before applying its layout.
    for set in if options.b_only { &["b"][..] } else { &["a", "b"][..] } {
        let path = folder.join(set).join(asset_odyssey::unlit_lightmap::MANIFEST_FILE);
        let entries: Vec<asset_odyssey::unlit_lightmap::ManifestEntry> = (maps.iter())
            .filter_map(|map| map.unlit_room.as_ref().map(|unlit| unlit.entry.clone()))
            .collect();
        if entries.is_empty() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let text = asset_odyssey::unlit_lightmap::write_manifest(&entries);
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    // A set baked earlier into the same folder may hold a `fill.txt` or a
    // `floor.txt` that this bake does not ask for.
    for name in [
        "fill.txt",
        "floor.txt",
        "probes.txt",
        PROBES_SUN,
        PROBES_HYBRID,
        PROBES_HYBRID_BIN,
        kjk_game::placeable_light::FILE,
        INDIRECT_FILE,
        kjk_game::sky_now::RECORD_FILE,
    ] {
        let _ = std::fs::remove_file(folder.join("b").join(name));
    }
    if options.indirect_sun {
        let path = folder.join("b").join(INDIRECT_FILE);
        let text = "# This set's lightmaps leave out the suns' direct light. The game draws the suns over them itself.\n";
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    if let Some(sun) = &options.sun {
        let suns = std::iter::once((sun.toward, sun.colour))
            .chain(sun.second)
            .filter(|(_, colour)| *colour != Vec3::ZERO)
            .map(|(way, colour)| (way.to_array(), colour.to_array()))
            .collect();
        let record = kjk_game::sky_now::Record {
            suns,
            soft_light: sun.sky.to_array(),
            width: sun.width,
        };
        let path = folder.join("b").join(kjk_game::sky_now::RECORD_FILE);
        std::fs::write(&path, record.text())
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    if !fills_b.is_empty() {
        let mut text = String::from(
            "# How much of its stored light each lightmap takes when the game loads it:\n\
             # the lightmap's name and the number its stored linear light is times.\n",
        );
        for map in maps.iter() {
            if let Some(fill) = fills_b.get(&map.name) {
                let _ = writeln!(text, "{} {fill:.6}", map.name);
            }
        }
        let path = folder.join("b").join("fill.txt");
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    // The floor (`GpuOptions::floor`): one share for every stored-backed
    // lightmap of set `b`, which the game holds each texel to. Synthesized
    // unlit room maps and mod prop maps have no vanilla stored lightmap, so
    // they are left out of `floor.txt`.
    if let Some(floor) = options.floor
        && maps.iter().any(|map| !map.has_no_stored())
    {
        let mut text = String::from(
            "# The least share of its stored linear light each texel of a lightmap shows when the game loads it:\n\
             # the lightmap's name and the share.\n",
        );
        for map in maps.iter().filter(|map| !map.has_no_stored()) {
            let _ = writeln!(text, "{} {floor:.3}", map.name);
        }
        let path = folder.join("b").join("floor.txt");
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    if std::env::var_os("KJK_PROBE_CHECK").is_some() && !probe_light.is_empty() {
        // Each probe's light from above against the upward texels under it.
        let mut ratios: Vec<f32> = Vec::new();
        for (k, (_, at)) in probes.iter().enumerate() {
            let under: Vec<usize> = (0..count)
                .filter(|&i| counts[i] && points[i].normal.z > 0.9)
                .filter(|&i| {
                    points[i].at.truncate().distance(at.truncate()) < 0.3
                        && PROBE_HEIGHTS.iter().any(|&h| (at.z - points[i].at.z - h).abs() < 0.3)
                })
                .collect();
            if under.is_empty() {
                continue;
            }
            let floor = under.iter().map(|&i| luma(stored_level(written_b[i]))).sum::<f32>() / under.len() as f32;
            if floor > 0.02 {
                ratios.push(luma(probe_light[6 * k + 2]) / floor);
            }
        }
        ratios.sort_by(f32::total_cmp);
        let at = |q: f32| ratios.get(((ratios.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(0.0);
        eprintln!("probe up over floor texel under it, {} probes: 10% {:.2}, median {:.2}, 90% {:.2}", ratios.len(), at(0.1), at(0.5), at(0.9));
    }
    // The probes and the vertices are written as a lightmap's texels are:
    // at their level over `GAIN`, which the game multiplies back. The trial
    // of 22 November 2026 wrote the probes at their whole level, and the
    // game showed them at twice their light.
    let placeable_count = (area.instances.iter())
        .filter(|instance| instance.kind == asset_odyssey::module::Kind::Placeable)
        .count();
    let refs = |texels: &[Option<usize>]| stored_refs(maps, points, texels);
    if !probes.is_empty() && !probe_light.is_empty() {
        let light: Vec<Vec3> = probe_light[..6 * probes.len()].iter().map(|light| *light / GAIN).collect();
        // A probe's six places stand at one point and share one texel.
        let stored: Vec<Option<usize>> = (0..probes.len()).map(|k| probe_stored[6 * k]).collect();
        let stored_refs = refs(&stored);
        if !options.b_only {
            write_probes(&folder.join("b").join("probes.txt"), probes, &light, &stored_refs)?;
        }
        if let Some((toward, colour)) = sun_of_probes.filter(|_| !options.b_only) {
            let unsunned: Vec<Vec3> = (0..6 * probes.len()).map(|j| probe_linear[j] - probe_sun[j]).collect();
            write_probes_sun(
                &folder.join("b").join(PROBES_SUN),
                probes,
                (&unsunned, &probe_sun),
                &stored_refs,
                toward,
                colour,
            )?;
        }
        if !probe_indirect_linear.is_empty() {
            write_probes_hybrid(
                &folder.join("b").join(PROBES_HYBRID_BIN),
                probes,
                (&probe_indirect_linear, &probe_scales, &probe_sun, &probe_sun2),
                &stored_refs,
                [sun_of_probes, sun2_of_probes],
                // A bake read once in the editor is written fast (`b_only`).
                if options.b_only {
                    asset_odyssey::lightmap::KLM_DEFLATE_FAST
                } else {
                    asset_odyssey::lightmap::KLM_DEFLATE
                },
            )?;
        }
    }
    lap("pictures: writing the probes".into(), &mut times);
    if !vertices.places.is_empty() && !probe_light.is_empty() {
        let mut light: Vec<Vec3> = probe_light[6 * probes.len()..].iter().map(|light| *light / GAIN).collect();
        let mut stored: Vec<Option<usize>> = probe_stored[6 * probes.len()..].to_vec();
        let filled = fill_vertices(vertices, &vertex_counts, &mut light, &mut stored);
        outln!(
            "  placeables: {} of {} have a mesh the bake lights, {} of them block rays, and {} hold lights of their own",
            still.len(),
            placeable_count,
            occluders.len(),
            own_lights.iter().filter(|own| !own.is_empty()).count(),
        );
        for (owner, (still, own)) in still.iter().zip(&own_lights).enumerate().filter(|(_, (_, own))| !own.is_empty()) {
            let mine: Vec<u32> = (vertices.owners.iter().zip(&seen))
                .filter(|(of, _)| **of == owner)
                .map(|(_, sees)| *sees)
                .collect();
            outln!(
                "    {} at {:.2} {:.2} {:.2} holds {} fitted lights of its own, and {} of its {} vertices see one of them past its own meshes",
                still.name,
                still.at.x,
                still.at.y,
                still.at.z,
                own.len(),
                mine.iter().filter(|sees| **sees != 0).count(),
                mine.len(),
            );
        }
        outln!(
            "  placeables: {} vertices lit, {} before the long triangles were split, {} of them under a smaller placeable",
            light.len(),
            vertices.before,
            covered.iter().filter(|covered| **covered).count(),
        );
        outln!(
            "  placeables: {} vertices inside a surface or under a placeable: {} filled from their neighbours, {} from the nearest vertex, {} left unfilled",
            vertex_counts.iter().filter(|counts| !**counts).count(),
            filled.rings,
            filled.nearest,
            filled.none
        );
        outln!(
            "  placeables: {} vertices take their room's fill or floor from a stored texel when the game loads them",
            stored.iter().filter(|stored| stored.is_some()).count()
        );
        write_placeables(
            &folder.join("b").join(kjk_game::placeable_light::FILE),
            &area.resref,
            vertices,
            &light,
            &refs(&stored),
        )?;
    } else if options.placeables {
        outln!(
            "  placeables: {} of {} have a mesh the bake may light, {} of them block rays",
            still.len(),
            placeable_count,
            occluders.len()
        );
    }
    if let Some(kinds) = &kinds {
        debug_pictures(folder, maps, points, kinds, &|i| stored_at(&points[i]), &shown_b)?;
    }
    lap("pictures".into(), &mut times);

    // The report.
    let mut report = String::new();
    if options.draft {
        report.push_str("A draft with lightmaps of half the size on each side (--draft). It is not for the game.\n");
    }
    let _ = writeln!(
        report,
        "{} from {} fitted lights, on {}",
        area.resref,
        lights.len(),
        gpu.name
    );
    let _ = writeln!(
        report,
        "  {} lightmaps, {} lightmaps of rooms with no walkable face kept {}",
        maps.len(),
        unwalked.len(),
        if options.stored_backdrop { "as stored" } else { "at half" }
    );
    let _ = writeln!(report, "  {} room triangles block rays", surfaces.len());
    if !far.is_empty() {
        let _ = writeln!(
            report,
            "  {} lights reach farther than {FAR_LIGHT} metres and are no lamps; the way to each from the area's middle",
            far.len()
        );
        let (low, high) = bounds(surfaces);
        for light in far {
            let way = (light.at - (low + high) / 2.0).normalize_or_zero();
            let _ = writeln!(
                report,
                "    toward {:.3} {:.3} {:.3}, colour {:.3} {:.3} {:.3}, reach {:.0}",
                way.x, way.y, way.z, light.colour.x, light.colour.y, light.colour.z, light.radius
            );
        }
    }
    if grass > 0 {
        let _ = writeln!(
            report,
            "  {grass} new texels lie under the grass and on no drawn mesh"
        );
    }
    let _ = writeln!(
        report,
        "  {} new texels on a surface, {} on a triangle and not inside a wall",
        points.len(),
        counted.len()
    );
    let _ = writeln!(
        report,
        "  {SAMPLES} shadow rays a light over its lamp, shadows smoothed over {SMOOTH_RINGS} rings of texels, {BOUNCES} bounces of {BOUNCE_RAYS} rays"
    );
    let _ = writeln!(
        report,
        "  {} of {} lights cast their shadows from their lamp's glass, {} glass triangles cast no shadow on the lights",
        lamps.on_glass,
        lights.len(),
        groups.glass
    );
    report.push_str(&light_means);
    let _ = writeln!(
        report,
        "  where the lights' light goes, over {} texels and one ray to each light's nearest place: {:.1}% reaches the texel, {:.1}% is behind the texel's own surface, {:.1}% is blocked by a glowing surface, {:.1}% by another surface",
        losses.texels,
        100.0 * losses.reached,
        100.0 * losses.behind,
        100.0 * losses.glowing,
        100.0 * losses.other
    );
    let _ = writeln!(
        report,
        "  each room: texels, live; a before its scale, a, its scale; b's target, b before its scale, b, its scale"
    );
    for (room, b) in rooms_a.rooms.iter().zip(&rooms_b.rooms) {
        let a = match shown_a.is_empty() {
            true => "not baked".to_string(),
            false => format!("{:.4} {:.4} x{:.3}", room.before, room.after, room.scale),
        };
        let _ = writeln!(
            report,
            "    {}: {}, live {:.4}; a {a}; b {:.4} {:.4} {:.4} x{:.3}",
            room.name, room.texels, room.target, b.target, b.before, b.after, b.scale
        );
    }
    let _ = writeln!(
        report,
        "  each room's original level, the mean of its stored lightmaps, their mean colour, and its level where it is lit"
    );
    for (name, (sum, texels, squares, lumas)) in &original {
        let colour = *sum / *texels as f32;
        let _ = writeln!(
            report,
            "    {name}: original {:.4}, colour {:.3} {:.3} {:.3}, lit {:.4}",
            luma(colour),
            colour.x,
            colour.y,
            colour.z,
            squares / lumas.max(1e-9)
        );
    }
    if let (Some(day), Some(sun)) = (&options.day, &options.sun) {
        // Nothing after this reads the normal bake's light. A day needs the
        // room, so an open bake keeps none of it either.
        drop((kinds, shown_a, shown_b, written_b, dir_vecs, dir_strengths, counted, even_weights, sunlit));
        let probe_texels: Vec<Option<usize>> = (0..probes.len()).map(|k| probe_stored.get(6 * k).copied().flatten()).collect();
        let before = Rc::new(Before {
            made_from: made_from(options, lights, far)?,
            folder: folder.to_path_buf(),
            counts: counts.clone(),
            vertex_counts: vertex_counts.clone(),
            sky_seen: sky_seen.ok_or("a day needs what the sky's rays gave")?,
            probe_scales,
            probe_refs: refs(&probe_texels),
            vertex_stored: probe_stored[probe_stored.len().min(6 * probes.len())..].to_vec(),
            report: report.clone(),
        });
        let lamps = lamps_b.ok_or("a day needs the lamps' light")?;
        day_after(&before, (day, sun), Some(lamps), &texels, &rings, &mut kept.day, &mut |name| lap(name, &mut times))?;
        kept.before = Some(before);
    }
    Ok(with_times(report, &times, started))
}

/// `report` with how long each step took.
fn with_times(mut report: String, times: &[(String, f64)], started: Instant) -> String {
    for (name, seconds) in times {
        let _ = writeln!(report, "  {name}: {seconds:.1} seconds");
    }
    let _ = write!(report, "  {:.1} seconds in all", started.elapsed().as_secs_f64());
    report
}

/// The main way each texel's light comes from in Bevy's space, and how much
/// of the texel's light `shown` comes that way, from the sum of the ways of
/// its light, each times its level (`ways`).
fn main_ways(points: &[Point], ways: &[Vec3], shown: &[Vec3]) -> (Vec<Vec3>, Vec<f32>) {
    super::parallel(points.len(), |i| {
        let (normal, vec) = (points[i].normal, ways[i]);
        let bevy_n = Vec3::new(normal.x, normal.z, -normal.y);
        let bevy_v = Vec3::new(vec.x, vec.z, -vec.y);
        let mag = bevy_v.length();
        let unit = if mag > 1e-5 { bevy_v / mag } else { bevy_n };
        (unit, (mag / luma(shown[i]).max(1e-4)).clamp(0.0, 1.0))
    })
    .into_iter()
    .unzip()
}

/// A placeable that holds a fitted light this near its box blocks no ray
/// (metres).
const LAMP_CLEAR: f32 = 0.3;
/// The mark on a light in a cell's list that is the vertex's placeable's own
/// (`OWN_LIGHT` in `gpu.wgsl`).
const OWN_LIGHT: u32 = 1 << 31;
/// How far a vertex's place is moved toward the middle of the triangles
/// around it, at the most (metres), and at the most as a share of the way
/// there. A place at a crate's corner then sits on its own face and not on
/// the edge with the floor.
const VERTEX_INWARD: f32 = 0.03;
const VERTEX_INWARD_SHARE: f32 = 0.25;
/// How many rings of neighbours a vertex inside a surface takes its light
/// from, at the most.
const VERTEX_RINGS: usize = 8;

/// The vertices of the placeables' meshes that the bake lights, as places of
/// the passes.
#[derive(Default)]
struct Vertices {
    /// Each vertex's place and the way it faces, in order: mesh by mesh,
    /// placeable by placeable.
    places: Vec<(Vec3, Vec3)>,
    /// The room each vertex stands in, by its model's name.
    rooms: Vec<Option<String>>,
    /// The placeable each vertex belongs to, by its number in the list
    /// `vertex_places` was given.
    owners: Vec<usize>,
    /// Each mesh: the placeable's number among the area's instances, its
    /// model's name, the mesh's number, where its vertices start in
    /// `places`, and its triangles.
    meshes: Vec<VertexMesh>,
    /// How many vertices the meshes had before their long triangles were
    /// split (`kjk_game::placeable_light::subdivide`).
    before: usize,
}

/// A mesh of `Vertices`: the placeable's number among the area's
/// instances, its model's name, the mesh's number, where its vertices start
/// in `Vertices::places`, and its triangles.
type VertexMesh = (usize, String, usize, usize, Vec<[u32; 3]>);
/// The bounces of some lights (`bake_lights`).
struct Bounced {
    /// Each light's bounces on each texel, without what it started from.
    light: Vec<Vec<Vec3>>,
    /// The ways the last bounce of the last light came from, on each texel.
    ways: Vec<Vec3>,
    /// What the probes' and the vertices' places gather of the last light.
    probes: Vec<Vec3>,
}
/// The counted texels and the counted texel nearest each probe's place.
type Nearest = (Vec<bool>, Rc<Vec<Option<usize>>>);

/// Each vertex of each mesh of `still` that the bake lights as a place:
/// moved toward the middle of its triangles by `VERTEX_INWARD` at the most,
/// lifted by `LIFT` along its normal, and facing its normal. A mesh that a
/// clip moves is taken where it rests. A vertex stands in the room of its
/// placeable's origin.
fn vertex_places(area: &AreaIr, reader: &mut Reader, still: &[Still]) -> Vertices {
    let placement = crate::room_lights::place(reader, area);
    let mut vertices = Vertices::default();
    for (owner, placeable) in still.iter().enumerate() {
        let lifted = placeable.at + Vec3::Z * 0.5;
        let room = crate::room_lights::room_at(&placement.walk_boxes, lifted.to_array())
            .map(|room| area.rooms[room].model.to_ascii_lowercase());
        for (number, mesh) in placeable.model.ir.meshes.iter().enumerate() {
            if !placeable.lit[number] {
                continue;
            }
            // The game draws the mesh with its long triangles split, and the
            // bake lights the vertices of the split mesh.
            vertices.before += mesh.positions.len();
            let divided = kjk_game::placeable_light::subdivide(mesh);
            let mesh = &divided;
            let corners = placeable.corners(mesh);
            let normals = placeable.normals(mesh);
            let triangles: Vec<[u32; 3]> = (mesh.indices.as_chunks::<3>().0.iter())
                .filter(|triangle| triangle.iter().all(|&i| (i as usize) < corners.len()))
                .copied()
                .collect();
            // The middle of the triangles around each vertex.
            let mut middles = vec![(Vec3::ZERO, 0.0f32); corners.len()];
            for triangle in &triangles {
                let middle = triangle.iter().map(|&i| corners[i as usize]).sum::<Vec3>() / 3.0;
                for &i in triangle {
                    middles[i as usize].0 += middle;
                    middles[i as usize].1 += 1.0;
                }
            }
            let start = vertices.places.len();
            for (k, corner) in corners.iter().enumerate() {
                let (sum, weight) = middles[k];
                let mut at = *corner;
                if weight > 0.0 {
                    let toward = sum / weight - *corner;
                    let length = toward.length();
                    if length > 1e-6 {
                        at += toward * ((VERTEX_INWARD_SHARE * length).min(VERTEX_INWARD) / length);
                    }
                }
                let normal = normals[k];
                vertices.places.push((at + normal * LIFT, if normal == Vec3::ZERO { Vec3::Z } else { normal }));
                vertices.rooms.push(room.clone());
                vertices.owners.push(owner);
            }
            vertices.meshes.push((placeable.object, placeable.name.clone(), number, start, triangles));
        }
    }
    vertices
}

/// Which of its placeable's own lights (`own_lights`) each vertex sees past
/// the placeable's own meshes, one bit for each light in the order of its
/// list. A vertex of a placeable with no light of its own has no bits.
///
/// A placeable that holds a light blocks no ray in the passes, so this is
/// the only shadow its own meshes cast from its own light. The terminal of
/// danm13 has its light in front of its screen. Without this test the light
/// reached the terminal's post and the back of its panel, and the whole
/// terminal came out bright blue. Meshes that glow are the lamp's glass and
/// cast no shadow, as in the room's bake (`lamps`). A light shut inside the
/// placeable's meshes reaches none of its vertices, as before its own lights
/// were let in.
fn own_seen(vertices: &Vertices, still: &[Still], own_lights: &[Vec<u32>], lights: &[Fitted]) -> Vec<u32> {
    let blockers: Vec<Vec<[Vec3; 3]>> = (still.iter().zip(own_lights))
        .map(|(still, own)| {
            if own.is_empty() {
                return Vec::new();
            }
            (still.model.ir.meshes.iter())
                .filter(|mesh| {
                    mesh.skin.is_none()
                        && mesh.dangly.is_none()
                        && mesh.transparency_hint == 0
                        && mesh.alpha >= 0.99
                        && mesh.self_illum.iter().all(|value| *value <= 0.0)
                })
                .flat_map(|mesh| {
                    let world = still.corners(mesh);
                    (mesh.indices.as_chunks::<3>().0.iter())
                        .filter_map(|&[a, b, c]| {
                            let corner = |i: u32| world.get(i as usize).copied();
                            Some([corner(a)?, corner(b)?, corner(c)?])
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .collect();
    (vertices.places.iter().zip(&vertices.owners))
        .map(|((at, _), &owner)| {
            let mut seen = 0u32;
            for (bit, &number) in own_lights[owner].iter().enumerate().take(32) {
                let light = &lights[number as usize];
                let goal = light.at + light.way * (*at - light.at).dot(light.way).clamp(-light.half, light.half);
                let way = goal - *at;
                let far = way.length() - OWN_SHADOW_SHORT;
                if far <= 0.0 || !blockers[owner].iter().any(|corners| meets(*at, way.normalize(), far, corners)) {
                    seen |= 1 << bit;
                }
            }
            seen
        })
        .collect()
}

/// How far short of its own light a vertex's shadow ray stops (metres).
const OWN_SHADOW_SHORT: f32 = 0.02;

/// Whether a ray from `from` along `toward` meets the triangle `corners`
/// beyond a millimetre and within `far`.
fn meets(from: Vec3, toward: Vec3, far: f32, corners: &[Vec3; 3]) -> bool {
    let [a, b, c] = *corners;
    let (ab, ac) = (b - a, c - a);
    let p = toward.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-9 {
        return false;
    }
    let inverse = 1.0 / det;
    let s = from - a;
    let u = s.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(ab);
    let v = toward.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = ac.dot(q) * inverse;
    t > 1e-3 && t < far
}

/// How far beyond a placeable's box a vertex still counts as under it in
/// `covered_vertices` (metres). A vertex's place is lifted by `LIFT` off its
/// surface.
const COVER_MARGIN: f32 = 0.03;

/// Which vertices of `vertices` stand inside the box of a smaller placeable
/// of `still` that blocks rays, such as the food on one of 203tel's oval
/// tables. Such a vertex is hidden under that placeable, and the rays from
/// it meet the placeable almost all round, so the bake makes it nearly
/// black. Blended across the triangles around it, its dark spread far past
/// the food, so the middle of the table came out dark. Such a vertex takes
/// the light of the vertices around it that are seen (`fill_vertices`).
///
/// The vertices beside the smaller placeable still count, and they keep the
/// shade it casts. The room's texels are not changed, so the floor keeps its
/// dark ring around a crate.
fn covered_vertices(vertices: &Vertices, still: &[Still], own_lights: &[Vec<u32>]) -> Vec<bool> {
    // Each placeable's box over its meshes that block rays, and its volume.
    let boxes: Vec<Option<(Vec3, Vec3, f32)>> = (still.iter().zip(own_lights))
        .map(|(still, own)| {
            if !own.is_empty() {
                return None;
            }
            let corners: Vec<Vec3> = (still.model.ir.meshes.iter())
                .filter(|mesh| mesh.skin.is_none() && mesh.dangly.is_none())
                .flat_map(|mesh| still.corners(mesh))
                .collect();
            if corners.is_empty() {
                return None;
            }
            let low = corners.iter().fold(Vec3::splat(f32::MAX), |low, p| low.min(*p));
            let high = corners.iter().fold(Vec3::splat(f32::MIN), |high, p| high.max(*p));
            let size = (high - low).max(Vec3::splat(0.01));
            Some((low, high, size.x * size.y * size.z))
        })
        .collect();
    let volume_of = |owner: usize| {
        let corners: Vec<Vec3> = still[owner].model.ir.meshes.iter().flat_map(|mesh| still[owner].corners(mesh)).collect();
        let low = corners.iter().fold(Vec3::splat(f32::MAX), |low, p| low.min(*p));
        let high = corners.iter().fold(Vec3::splat(f32::MIN), |high, p| high.max(*p));
        let size = (high - low).max(Vec3::splat(0.01));
        size.x * size.y * size.z
    };
    let volumes: Vec<f32> = (0..still.len()).map(volume_of).collect();
    (vertices.places.iter().zip(&vertices.owners))
        .map(|((at, _), &owner)| {
            boxes.iter().enumerate().any(|(other, found)| {
                found.is_some_and(|(low, high, volume)| {
                    other != owner
                        && volume < volumes[owner]
                        && at.cmpge(low - Vec3::splat(COVER_MARGIN)).all()
                        && at.cmple(high + Vec3::splat(COVER_MARGIN)).all()
                })
            })
        })
        .collect()
}

/// How much a neighbour that faces another way counts in `fill_vertices`,
/// against 1 for one that faces the same way.
const VERTEX_ASKEW: f32 = 0.05;

/// How much the light of a vertex facing `from` counts toward one facing
/// `to` in `fill_vertices`. A corner of a crate's top takes the light of the
/// top beside it before that of the side under it.
fn facing_weight(to: Vec3, from: Vec3) -> f32 {
    let along = to.dot(from).max(0.0);
    VERTEX_ASKEW + along * along
}

/// How many vertices `fill_vertices` filled, by the way it found their light.
#[derive(Default)]
struct Filled {
    /// From neighbours on the same mesh.
    rings: usize,
    /// From the nearest vertex of the same placeable whose place counts.
    nearest: usize,
    /// Left unfilled: the placeable has no vertex whose place counts.
    none: usize,
}

/// Gives each vertex whose place does not count (inside a wall or under the
/// floor) the light of the vertices near it whose places do.
///
/// First it takes the mean light of its neighbours on its mesh, a ring at a
/// time, `VERTEX_RINGS` times at most. A vertex is a neighbour of another
/// when a triangle joins them or when they stand at the same place, as the
/// corners of a crate's faces do. A neighbour counts by how closely it faces
/// the same way (`facing_weight`).
///
/// A vertex that no ring reaches takes the light of the nearest vertex of
/// its placeable whose place counts, among those that face its way when
/// there are any. Without it such a vertex kept the light the passes gave
/// its place inside the surface. A vertex is left as it is only when no
/// vertex of its placeable counts.
///
/// A filled vertex takes the stored texel of its fill (`stored`) from the
/// neighbour that counts most, or from the nearest vertex it took its light
/// from. The light it takes holds no fill, so the game adds that texel's
/// fill to the mean of its neighbours' light, where the bake had the mean
/// of their light with the fill. The two differ a little where the
/// neighbours' fills differ.
fn fill_vertices(vertices: &Vertices, counts: &[bool], light: &mut [Vec3], stored: &mut [Option<usize>]) -> Filled {
    let mut filled = Filled::default();
    let mut known: Vec<bool> = counts.to_vec();
    for (m, (_, _, _, start, triangles)) in vertices.meshes.iter().enumerate() {
        let end = (vertices.meshes.get(m + 1)).map_or(vertices.places.len(), |(_, _, _, next, _)| *next);
        let size = end - start;
        let mut next: Vec<Vec<usize>> = vec![Vec::new(); size];
        for triangle in triangles {
            for a in 0..3 {
                for b in 0..3 {
                    if a != b {
                        next[triangle[a] as usize].push(triangle[b] as usize);
                    }
                }
            }
        }
        let mut same: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for k in 0..size {
            let key = (vertices.places[start + k].0 * 100.0).round().as_ivec3().to_array();
            same.entry(key).or_default().push(k);
        }
        for group in same.values() {
            for &k in group {
                next[k].extend(group.iter().filter(|&&other| other != k));
            }
        }
        for _ in 0..VERTEX_RINGS {
            let before: Vec<bool> = known[*start..end].to_vec();
            let mut any = false;
            for k in (0..size).filter(|&k| !before[k]) {
                let facing = vertices.places[start + k].1;
                let (sum, weight) = (next[k].iter().filter(|&&other| before[other]))
                    .map(|&other| {
                        let weight = facing_weight(facing, vertices.places[start + other].1);
                        (light[start + other] * weight, weight)
                    })
                    .fold((Vec3::ZERO, 0.0), |(sum, total), (light, weight)| (sum + light, total + weight));
                if weight > 0.0 {
                    light[start + k] = sum / weight;
                    // The stored texel of the fill is the one of the
                    // neighbour that counts most, of the nearest number
                    // among equals.
                    let heaviest = (next[k].iter().copied().filter(|&other| before[other]))
                        .map(|other| (facing_weight(facing, vertices.places[start + other].1), other))
                        .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
                    if let Some((_, other)) = heaviest {
                        stored[start + k] = stored[start + other];
                    }
                    known[start + k] = true;
                    filled.rings += 1;
                    any = true;
                }
            }
            if !any {
                break;
            }
        }
    }
    // The vertices no ring reached, from the nearest that count on their
    // placeable.
    let mut by_owner: HashMap<usize, Vec<usize>> = HashMap::new();
    for (k, owner) in vertices.owners.iter().enumerate() {
        by_owner.entry(*owner).or_default().push(k);
    }
    for members in by_owner.values() {
        let sources: Vec<usize> = members.iter().copied().filter(|&k| counts[k]).collect();
        for &k in members.iter().filter(|&&k| !known[k]) {
            let (at, facing) = vertices.places[k];
            let nearest = |facing_only: bool| {
                (sources.iter().copied())
                    .filter(|&other| !facing_only || facing.dot(vertices.places[other].1) > 0.0)
                    .min_by(|&a, &b| {
                        at.distance_squared(vertices.places[a].0)
                            .total_cmp(&at.distance_squared(vertices.places[b].0))
                    })
            };
            match nearest(true).or_else(|| nearest(false)) {
                Some(other) => {
                    light[k] = light[other];
                    stored[k] = stored[other];
                    filled.nearest += 1;
                }
                None => filled.none += 1,
            }
        }
    }
    filled
}

/// The stored texels that a bake's file names for the game to read a
/// place's fill from (`kjk_game::stored_fill`).
struct StoredRefs {
    /// Each lightmap the file names, with the width and height of the
    /// bake's grid of texels on it.
    maps: Vec<(String, usize, usize)>,
    /// Each place's lightmap, by its number in `maps`, and its texel in
    /// that grid, row by row. `None` for a place that takes no fill from
    /// the stored light.
    at: Vec<Option<(usize, usize)>>,
}

impl StoredRefs {
    /// The file's lines that name its lightmaps, after its format.
    fn header(&self, text: &mut String) {
        let _ = writeln!(text, "format {}", kjk_game::bake_fingerprint::FORMAT);
        for (name, width, height) in &self.maps {
            let _ = writeln!(text, "{}", kjk_game::stored_fill::map_line(name, *width, *height));
        }
    }

    /// The word that names place `k`'s stored texel, with a space before
    /// it, or nothing.
    fn word(&self, k: usize) -> String {
        self.at[k].map_or(String::new(), |(map, texel)| {
            format!(" {}", kjk_game::stored_fill::word(map, texel))
        })
    }

    /// `word`, or the short word `stored_fill::SAME` when place `k` names
    /// the same texel as place `before`.
    fn word_after(&self, k: usize, before: Option<usize>) -> String {
        match (self.at[k], before.and_then(|before| self.at[before])) {
            (Some(now), Some(then)) if now == then => format!(" {}", kjk_game::stored_fill::SAME),
            _ => self.word(k),
        }
    }
}

/// The lightmaps and texels of `texels`, each a texel of `points` or none.
fn stored_refs(maps: &[Stored], points: &[Point], texels: &[Option<usize>]) -> StoredRefs {
    let mut numbers: std::collections::BTreeMap<usize, usize> = Default::default();
    let mut refs = StoredRefs { maps: Vec::new(), at: Vec::with_capacity(texels.len()) };
    for texel in texels {
        refs.at.push(texel.map(|i| {
            let map = points[i].map();
            let number = *numbers.entry(map).or_insert_with(|| {
                let stored = &maps[map];
                refs.maps.push((stored.name.clone(), stored.width * stored.scale, stored.height * stored.scale));
                refs.maps.len() - 1
            });
            (number, points[i].texel())
        }));
    }
    refs
}

/// Writes the placeables' light to `path` (`kjk_game::placeable_light::read`
/// reads it): a line for each mesh with its placeable's number among the
/// area's instances, its model, the mesh's number, how many vertices it has,
/// and the light of each vertex at the level a lightmap of set `b` stores.
/// A vertex that takes its room's fill from the stored light holds its
/// light without it, and the word after its light names the stored texel
/// the game reads the fill from (`stored`).
fn write_placeables(
    path: &Path,
    area: &str,
    vertices: &Vertices,
    light: &[Vec3],
    stored: &StoredRefs,
) -> Result<(), String> {
    let mut text = String::from(
        "# The light on each vertex of each placeable's mesh that the bake lights (crates/game/src/placeable_light.rs):\n\
         # mesh, the placeable's number among the area's instances, its model, the mesh's number, how many\n\
         # vertices it has, and each vertex's r g b at the level the lightmaps of this set store.\n\
         # The light holds nothing of the game's own lightmaps. After a vertex's r g b, @<map>:<texel> names the\n\
         # texel of a stored lightmap listed under `map` (its name, and the width and height of the bake's grid),\n\
         # whose light the game adds as fill.txt and floor.txt ask (crates/game/src/stored_fill.rs). A lone @\n\
         # names the texel of the vertex before it on the line.\n",
    );
    let _ = writeln!(text, "area {area}");
    stored.header(&mut text);
    for (k, (object, model, number, start, _)) in vertices.meshes.iter().enumerate() {
        let end = vertices.meshes.get(k + 1).map_or(light.len(), |(_, _, _, next, _)| *next);
        let _ = write!(text, "mesh {object} {model} {number} {}", end - start);
        for (offset, value) in light[*start..end].iter().enumerate() {
            let word = stored.word_after(start + offset, offset.checked_sub(1).map(|before| start + before));
            let _ = write!(text, " {:.4} {:.4} {:.4}{word}", value.x, value.y, value.z);
        }
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// The ways a probe's six places face, in the area's space (z up), in the
/// order of the game's probes (`AXES` in `crates/game/src/light_probes.rs`):
/// east, west, up, down, south, north.
const PROBE_AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Z,
    Vec3::NEG_Z,
    Vec3::NEG_Y,
    Vec3::Y,
];
/// The slot of `PROBE_AXES` that faces up.
const FROM_ABOVE: usize = 2;
/// How far apart the probes stand, the low and high layers above walkable
/// floors, the ceiling clearance for safe upper placement, and how far apart
/// two storeys must be to each have their own probes (metres).
const PROBE_SPACING: f32 = 1.0;
const PROBE_HEIGHTS: [f32; 2] = [0.6, 1.8];
const CEILING_CLEARANCE: f32 = 0.25;
const PROBE_STOREY: f32 = 1.5;

/// Where the area's probes stand, with the name of each one's room: on a
/// grid `PROBE_SPACING` apart, at dual heights over each walkable face of a
/// room's walkmesh (skipping or clamping against low ceilings via `level`).
fn probe_places(reader: &Reader, area: &AreaIr, level: &Level<super::Corners>) -> Vec<(String, Vec3)> {
    let mut places = Vec::new();
    for room in &area.rooms {
        let floor = reader.walkable_faces(&room.model);
        let mut heights: std::collections::BTreeMap<(i32, i32), Vec<f32>> = Default::default();
        for face in &floor {
            let [a, b, c] = face.map(Vec3::from_array);
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            for gx in (low.x / PROBE_SPACING).ceil() as i32..=(high.x / PROBE_SPACING).floor() as i32 {
                for gy in (low.y / PROBE_SPACING).ceil() as i32..=(high.y / PROBE_SPACING).floor() as i32 {
                    let (x, y) = (gx as f32 * PROBE_SPACING, gy as f32 * PROBE_SPACING);
                    if let Some(z) = height_at([a, b, c], x, y) {
                        heights.entry((gx, gy)).or_default().push(z);
                    }
                }
            }
        }
        let room_name = room.model.to_ascii_lowercase();
        for ((gx, gy), mut at) in heights {
            at.sort_by(f32::total_cmp);
            at.dedup_by(|a, b| (*a - *b).abs() < PROBE_STOREY);
            let (x, y) = (gx as f32 * PROBE_SPACING, gy as f32 * PROBE_SPACING);
            for z in at {
                let ceiling = level
                    .first_hit(Vec3::new(x, y, z + 0.15), Vec3::Z, 2.2)
                    .map(|(_, t)| 0.15 + t);
                let low_h = ceiling.map_or(PROBE_HEIGHTS[0], |c| (c - CEILING_CLEARANCE).clamp(0.25, PROBE_HEIGHTS[0]));
                places.push((room_name.clone(), Vec3::new(x, y, z + low_h)));
                if ceiling.is_none_or(|c| c >= PROBE_HEIGHTS[1] + CEILING_CLEARANCE) {
                    places.push((room_name.clone(), Vec3::new(x, y, z + PROBE_HEIGHTS[1])));
                }
            }
        }
    }
    places
}

/// The rooms, by their names in lower case, where another room draws the
/// floor under more than half of the probes. `drawn_by` gives the room whose
/// lightmapped mesh is under a place. A remastered area may draw its whole ground in one
/// room's model and leave the other rooms' models without a floor.
fn floorless_rooms(
    probes: &[(String, Vec3)],
    drawn_by: impl Fn(Vec3) -> Option<String>,
) -> std::collections::BTreeSet<String> {
    let mut rooms: HashMap<&str, (usize, usize)> = HashMap::new();
    for (room, at) in probes {
        let (all, others) = rooms.entry(room).or_default();
        *all += 1;
        *others += usize::from(drawn_by(*at).is_some_and(|by| !by.eq_ignore_ascii_case(room)));
    }
    (rooms.into_iter())
        .filter(|(_, (all, others))| 2 * others > *all)
        .map(|(room, _)| room.to_string())
        .collect()
}

/// The height of triangle `[a, b, c]` over the point `x`, `y`, or `None`
/// when the point is not over it.
fn height_at([a, b, c]: [Vec3; 3], x: f32, y: f32) -> Option<f32> {
    let d = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if d.abs() < 1e-9 {
        return None;
    }
    let u = ((b.y - c.y) * (x - c.x) + (c.x - b.x) * (y - c.y)) / d;
    let v = ((c.y - a.y) * (x - c.x) + (a.x - c.x) * (y - c.y)) / d;
    let w = 1.0 - u - v;
    (u >= -1e-4 && v >= -1e-4 && w >= -1e-4).then_some(u * a.z + v * b.z + w * c.z)
}

/// Writes the probes' light to `path`: a line for each probe with its
/// room, its place and the light on each of its six sides, in the order of
/// `PROBE_AXES`, at the level a lightmap of set `b` stores. A probe that
/// takes its room's fill from the stored light holds its light without it,
/// and the line ends with the stored texel the game reads the fill from
/// (`stored`).
fn write_probes(path: &Path, probes: &[(String, Vec3)], light: &[Vec3], stored: &StoredRefs) -> Result<(), String> {
    let mut text = String::from(
        "# The light on each probe, as the game's probes hold it (crates/game/src/light_probes.rs):\n\
         # its room, its place (x y z), and the light on a surface facing east, west, up, down,\n\
         # south and north, each r g b at the level the lightmaps of this set store.\n\
         # The light holds nothing of the game's own lightmaps. A last word @<map>:<texel> names the texel\n\
         # of a stored lightmap listed under `map`, whose light the game adds to the six sides as fill.txt\n\
         # and floor.txt ask (crates/game/src/stored_fill.rs).\n",
    );
    stored.header(&mut text);
    for (k, (room, at)) in probes.iter().enumerate() {
        let _ = write!(text, "{room} {:.3} {:.3} {:.3}", at.x, at.y, at.z);
        for side in &light[6 * k..6 * k + 6] {
            let _ = write!(text, " {:.4} {:.4} {:.4}", side.x, side.y, side.z);
        }
        text.push_str(&stored.word(k));
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// The file of a bake's set that holds the probes for the live sun
/// (`write_probes_sun`).
const PROBES_SUN: &str = "probes-sun.txt";
/// Legacy text file name (removed on re-bake).
const PROBES_HYBRID: &str = kjk_game::light_probes::HYBRID_FILE;
/// Compact binary file holding indirect-only 3D probes for hybrid
/// live direct fitted-light and sun shading (`write_probes_hybrid`).
const PROBES_HYBRID_BIN: &str = kjk_game::light_probes::HYBRID_BIN_FILE;

/// Writes indirect-only 3D probes and live sun metadata to `path` in compact
/// deflate-compressed `KJP1` binary format (`viewer::baked_probes`).
fn write_probes_hybrid(
    path: &Path,
    probes: &[(String, Vec3)],
    (indirect, scales, probe_sun, probe_sun2): (&[Vec3], &[f32], &[Vec3], &[Vec3]),
    stored: &StoredRefs,
    [sun1, sun2]: [Option<(Vec3, Vec3)>; 2],
    level: u8,
) -> Result<(), String> {
    let pack_sun = |sun: Option<(Vec3, Vec3)>| {
        let Some((toward, colour)) = sun else {
            return (None, None);
        };
        let way = Vec3::new(toward.x, toward.z, -toward.y).normalize_or_zero();
        let facing: f32 = PROBE_AXES.iter().map(|axis| axis.dot(toward).max(0.0)).sum();
        let strength = luma(colour).max(1e-6);
        (
            Some((way.to_array(), colour.to_array())),
            Some((facing, strength)),
        )
    };
    let (sun1_bin, s1_meta) = pack_sun(sun1);
    let (sun2_bin, s2_meta) = pack_sun(sun2);

    let mut room_index = std::collections::BTreeMap::<String, u16>::new();
    let mut rooms = Vec::<String>::new();
    let mut records = Vec::with_capacity(probes.len());
    for (k, (room, at)) in probes.iter().enumerate() {
        let room_idx = if let Some(&idx) = room_index.get(room) {
            idx
        } else {
            let idx = u16::try_from(rooms.len()).map_err(|_| "too many probe rooms".to_string())?;
            rooms.push(room.clone());
            room_index.insert(room.clone(), idx);
            idx
        };
        let sun_vis = |meta: Option<(f32, f32)>, samples: &[Vec3]| -> f32 {
            meta.map_or(0.0, |(facing, strength)| {
                let reached: f32 = samples[6 * k..6 * k + 6].iter().map(|light| luma(*light)).sum();
                (reached / (strength * facing).max(1e-6)).clamp(0.0, 1.0)
            })
        };
        let sun1_vis = sun_vis(s1_meta, probe_sun);
        let sun2_vis = sun_vis(s2_meta, probe_sun2);
        let direct_scale = scales.get(k).copied().unwrap_or(1.0);
        let ind = std::array::from_fn(|s| indirect[6 * k + s].max(Vec3::ZERO).to_array());
        let stored_ref = stored.at[k].map(|(m, t)| (m as u16, t as u32));
        records.push(asset_odyssey::lightmap::HybridProbeRecord {
            room_idx,
            at: at.to_array(),
            direct_scale,
            sun1_vis,
            sun2_vis,
            indirect: ind,
            stored_ref,
        });
    }
    let set = asset_odyssey::lightmap::HybridProbeSet {
        format: kjk_game::bake_fingerprint::FORMAT,
        sun1: sun1_bin,
        sun2: sun2_bin,
        rooms,
        maps: stored.maps.clone(),
        probes: records,
    };
    let bytes = asset_odyssey::lightmap::encode_hybrid_probes_at(&set, level)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    std::fs::write(path, bytes).map_err(|error| format!("{}: {error}", path.display()))
}

/// Writes the probes for the live sun to `path`, which the game reads under
/// `KJK_PROBE_SUN=on` (`baked_probes` in `crates/game/src/viewer.rs`).
///
/// The first line gives the sun's way (Bevy's space, toward the sun), its
/// linear colour, and the bake's curve (`eased_level`): its gamma, its knee
/// and how far it lets light go over the knee. Each further line gives a
/// probe's room, its place, the share of the sun that reaches it, and the
/// linear light on its six sides without the sun's direct light, before the
/// curve. The sky, the fitted lights at the room's scale, the room's fill
/// and every bounce, the sun's among them, stay in it.
///
/// The shader adds the sun's colour times how squarely a surface faces the
/// sun times the share, and then puts the sum through the same curve. A
/// room's scale is for its lamps alone, so the sun takes none.
///
/// The share is the sun's light on the probe's sides that face the sun over
/// what those sides would take with nothing in the way. The pass gives each
/// side the share of `SUN_RAYS` rays that reach the sun times how squarely
/// it faces it, so the sum over the sides is a mean of their shares weighed
/// by how squarely each faces the sun.
///
/// A probe that takes its room's fill from the stored light holds its light
/// without it, and the line ends with the stored texel the game reads the
/// fill from (`stored`), as in `write_probes`.
fn write_probes_sun(
    path: &Path,
    probes: &[(String, Vec3)],
    (light, sun): (&[Vec3], &[Vec3]),
    stored: &StoredRefs,
    toward: Vec3,
    colour: Vec3,
) -> Result<(), String> {
    // The area's space (z up) to Bevy's (y up), as `PROBE_AXES` map to the
    // game's `AXES`: east is x, up is y and south is z.
    let way = Vec3::new(toward.x, toward.z, -toward.y);
    let facing: f32 = PROBE_AXES.iter().map(|axis| axis.dot(toward).max(0.0)).sum();
    let strength = luma(colour).max(1e-6);
    let mut text = String::from(
        "# The probes for the live sun (crates/kjk/src/detail_bake/gpu.rs, write_probes_sun).\n\
         # sun: its way in Bevy's space (x y z), its linear colour (r g b), and the curve's gamma, knee and most over the knee.\n\
         # Then each probe: its room, its place (x y z), the share of the sun that reaches it, and the\n\
         # linear light without the sun on a surface facing east, west, up, down, south and north.\n\
         # The light holds nothing of the game's own lightmaps. A last word @<map>:<texel> names the texel\n\
         # of a stored lightmap listed under `map`, whose linear light the game adds as fill.txt and\n\
         # floor.txt ask (crates/game/src/stored_fill.rs).\n",
    );
    stored.header(&mut text);
    let _ = writeln!(
        text,
        "sun {:.5} {:.5} {:.5} {:.5} {:.5} {:.5} {GAMMA} {B_KNEE} {B_OVER}",
        way.x, way.y, way.z, colour.x, colour.y, colour.z
    );
    for (k, (room, at)) in probes.iter().enumerate() {
        let reached: f32 = sun[6 * k..6 * k + 6].iter().map(|light| luma(*light)).sum();
        let share = (reached / (strength * facing).max(1e-6)).clamp(0.0, 1.0);
        let _ = write!(text, "{room} {:.3} {:.3} {:.3} {share:.4}", at.x, at.y, at.z);
        for side in &light[6 * k..6 * k + 6] {
            let side = side.max(Vec3::ZERO);
            let _ = write!(text, " {:.5} {:.5} {:.5}", side.x, side.y, side.z);
        }
        text.push_str(&stored.word(k));
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// The fill's pattern (`GpuOptions::fill_stored`) at each probe's place and
/// each vertex: that of the counted texel of the same room nearest it
/// (`nearest`). A place with no such texel, or a bake without the stored
/// fill, takes 1, which is the pattern's mean over its room.
fn places_pattern(pattern: &[Vec3], nearest: &[Option<usize>], fill_stored: bool) -> Vec<Vec3> {
    if !fill_stored {
        return vec![Vec3::ONE; nearest.len()];
    }
    (nearest.iter())
        .map(|nearest| nearest.map_or(Vec3::ONE, |i| pattern[i]))
        .collect()
}

/// The counted texel of the same room nearest each of `at`, within 4
/// metres.
fn nearest_texels(
    maps: &[Stored],
    points: &[Point],
    counted: impl Fn(usize) -> bool,
    at: &[Vec3],
    map_of: &[Option<usize>],
) -> Vec<Option<usize>> {
    const CELL: f32 = PLACE_CELL;
    const RINGS: i32 = 8;
    // Each lightmap's room as a number: lightmaps of the same room share it.
    let mut numbers: HashMap<String, usize> = HashMap::new();
    let rooms: Vec<usize> = (maps.iter())
        .map(|map| {
            let next = numbers.len();
            *numbers.entry(room_name(map)).or_insert(next)
        })
        .collect();
    let grid = layers::Cells::new(points, counted);
    // A probe's six places stand at one point, so each run of places with
    // the same point and lightmap is searched once.
    let firsts: Vec<usize> = (0..at.len())
        .filter(|&k| k == 0 || at[k] != at[k - 1] || map_of[k] != map_of[k - 1])
        .collect();
    let found: Vec<Option<usize>> = super::parallel(firsts.len(), |run| {
            let k = firsts[run];
            let (at, map) = (&at[k], map_of[k]);
            let map = map?;
            let room = &rooms[map];
            let key = (*at / CELL).floor().as_ivec3();
            let mut best: Option<(f32, usize)> = None;
            for ring in 0..=RINGS {
                for dx in -ring..=ring {
                    for dy in -ring..=ring {
                        for dz in -ring..=ring {
                            if dx.abs().max(dy.abs()).max(dz.abs()) != ring {
                                continue;
                            }
                            for &i in grid.of(key + IVec3::new(dx, dy, dz)) {
                                let i = i as usize;
                                if rooms[points[i].map()] != *room {
                                    continue;
                                }
                                let apart = points[i].at.distance_squared(*at);
                                if best.is_none_or(|(least, _)| apart < least) {
                                    best = Some((apart, i));
                                }
                            }
                        }
                    }
                }
                // A texel of the next ring can be nearer than one found in
                // this ring's corner, so the search runs one ring on.
                if let Some((least, _)) = best
                    && least.sqrt() < ring as f32 * CELL
                {
                    break;
                }
            }
            best.map(|(_, i)| i)
        });
    let mut run = 0;
    (0..at.len())
        .map(|k| {
            if run + 1 < firsts.len() && firsts[run + 1] == k {
                run += 1;
            }
            found[run]
        })
        .collect()
}

/// `to` with `from` added, in the memory of `to` where nothing else holds it.
fn added_to(mut to: Rc<Vec<Vec3>>, from: Rc<Vec<Vec3>>) -> Rc<Vec<Vec3>> {
    Rc::make_mut(&mut to).iter_mut().zip(from.iter()).for_each(|(to, from)| *to += *from);
    to
}

/// The direction `way` as two numbers from -1 to 1: its point on an
/// octahedron, whose lower half is folded out (`unfolded` in `gpu.wgsl`).
fn folded(way: Vec3) -> [f32; 2] {
    let sum = way.abs().element_sum();
    if sum <= 0.0 {
        return [0.0; 2];
    }
    let [x, y, z] = (way / sum).to_array();
    if z >= 0.0 {
        return [x, y];
    }
    [(1.0 - y.abs()) * 1f32.copysign(x), (1.0 - x.abs()) * 1f32.copysign(y)]
}

fn luma(c: Vec3) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

/// Smooths the share of the lights each texel sees over its neighbours on
/// the same surface, as far as `SMOOTH_RINGS` texels around it
/// (`smoothing` in `layers.wgsl`). A neighbour counts when it faces the same way and lies
/// on the same plane.
/// The light without shadows is kept as it is, so a pool of light keeps its
/// shape and only a shadow's edge is softened. `shadowed` and `open` hold
/// the texels first; the triangles' middles after them are left alone.
fn smooth_shadows(
    texels: &layers::Texels,
    counts: &[bool],
    shadowed: &mut [Vec3],
    open: &[Vec3],
) -> Result<(), String> {
    let share = |i: usize| -> Vec3 {
        let o = open[i];
        let s = shadowed[i];
        Vec3::new(
            if o.x > 1e-6 { s.x / o.x } else { 1.0 },
            if o.y > 1e-6 { s.y / o.y } else { 1.0 },
            if o.z > 1e-6 { s.z / o.z } else { 1.0 },
        )
    };
    let shares = super::parallel(counts.len(), share);
    let shares = texels.smoothed(&shares, layers::Reach::Shadows)?;
    let counted = (shadowed.iter_mut().zip(shares).zip(open).zip(counts)).filter(|(_, counts)| **counts);
    counted.for_each(|(((shadowed, share), open), _)| *shadowed = *open * share);
    Ok(())
}

/// The colour that tells what a texel is in the pictures of
/// `KJK_BAKE_DEBUG`. Red is a texel inside a wall: too many of its rays meet
/// the back of a surface, and it does not count. Blue is a texel whose
/// centre lies off its triangle, on the ring the bake adds round a patch.
/// Magenta is a texel whose mesh normal faces away from its triangle.
/// Dark cyan is a texel that no light faces. Grey is the share of its
/// lights' light that reaches it past every shadow, white where all does.
fn texel_kind(point: &Point, counts: bool, open: Vec3, shadowed: Vec3) -> [u8; 3] {
    if !counts {
        return [220, 0, 0];
    }
    if !point.inside {
        return [0, 60, 230];
    }
    if point.shading().is_some_and(|shading| shading.dot(point.normal) < 0.0) {
        return [220, 0, 220];
    }
    if luma(open) < 1e-6 {
        return [0, 70, 70];
    }
    let share = (luma(shadowed) / luma(open)).clamp(0.0, 1.0);
    let grey = (40.0 + 215.0 * share) as u8;
    [grey, grey, grey]
}

/// Writes `debug/<lightmap>.png` into `folder` for `KJK_BAKE_DEBUG`, each
/// three pictures wide at the bake's own texels: what each texel is
/// (`texel_kind`, black where no triangle claims it), the stored lightmap,
/// and the lamps' set `b` as the bake shows it. `debug/texels.txt` gives
/// each lightmap's side of a stored texel in metres and how many texels
/// are of each kind.
fn debug_pictures(
    folder: &Path,
    maps: &[Stored],
    points: &[Point],
    kinds: &[[u8; 3]],
    stored: &dyn Fn(usize) -> Vec3,
    shown: &[Vec3],
) -> Result<(), String> {
    let out = folder.join("debug");
    std::fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
    let mut text = String::from(
        "# lightmap, stored texel side in metres (median), texels counted, inside a wall, off the triangle, normal away, unlit\n",
    );
    for (number, map) in maps.iter().enumerate() {
        let (w, h) = (map.width * map.scale, map.height * map.scale);
        let mut picture = image::RgbImage::new((3 * w) as u32, h as u32);
        let mut sizes = Vec::new();
        let mut tally = [0usize; 5];
        for (i, point) in points.iter().enumerate().filter(|(_, point)| point.map() == number) {
            let (x, y) = ((point.texel() % w) as u32, (point.texel() / w) as u32);
            let kind = kinds[i];
            picture.put_pixel(x, y, image::Rgb(kind));
            let s = stored(i).to_array().map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
            picture.put_pixel(x + w as u32, y, image::Rgb(s));
            let b = shown[i].to_array().map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
            picture.put_pixel(x + 2 * w as u32, y, image::Rgb(b));
            sizes.push(point.size);
            tally[match kind {
                [220, 0, 0] => 1,
                [0, 60, 230] => 2,
                [220, 0, 220] => 3,
                [0, 70, 70] => 4,
                _ => 0,
            }] += 1;
        }
        sizes.sort_by(f32::total_cmp);
        let side = sizes.get(sizes.len() / 2).copied().unwrap_or(0.0);
        let _ = writeln!(
            text,
            "{} {side:.3} {} {} {} {} {}",
            map.name, tally[0], tally[1], tally[2], tally[3], tally[4]
        );
        let path = out.join(format!("{}.png", map.name));
        picture.save(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    let path = out.join("texels.txt");
    std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Each room's level, and the scale of each lightmap's light from the
/// lights.
struct RoomLevels {
    rooms: Vec<RoomLevel>,
    /// The scale for each lightmap.
    scale: Vec<f32>,
}

struct RoomLevel {
    name: String,
    texels: usize,
    target: f32,
    before: f32,
    after: f32,
    scale: f32,
}

/// The rooms' names in their order, and each lightmap's room as a number
/// into them. Lightmaps of the same room share it.
fn room_numbers(maps: &[Stored]) -> (Vec<String>, Vec<usize>) {
    let names: Vec<String> = maps.iter().map(room_name).collect();
    let mut rooms = names.clone();
    rooms.sort();
    rooms.dedup();
    let room_of_map = (names.iter())
        .map(|name| rooms.binary_search(name).unwrap_or(0))
        .collect();
    (rooms, room_of_map)
}

/// The texels of `counted` by their room, in the order of `counted`.
fn texels_by_room(
    maps: &[Stored],
    points: &[Point],
    counted: &[usize],
) -> std::collections::BTreeMap<String, Vec<usize>> {
    let (rooms, room_of_map) = room_numbers(maps);
    let mut lists: Vec<Vec<usize>> = vec![Vec::new(); rooms.len()];
    for &i in counted {
        lists[room_of_map[points[i].map()]].push(i);
    }
    (rooms.into_iter().zip(lists))
        .filter(|(_, texels)| !texels.is_empty())
        .collect()
}

/// The room a lightmap belongs to: its name before `_lm`. A prop's
/// lightmap belongs to the room the prop stands in, and a new lightmap of a
/// room's replacement to that room.
fn room_name(map: &Stored) -> String {
    match (&map.prop, &map.room) {
        (Some(prop), _) => prop.room.clone(),
        (None, Some(room)) => room.clone(),
        (None, None) => room_of_name(&map.name),
    }
}

/// Each room's level in the game today, by its name: the sum of its stored
/// lightmaps over its counted texels, how many there are, the sum of their
/// levels' squares and the sum of their levels. Its original level is the
/// mean, and its `lit` level is the mean with each texel counted by its own
/// stored level (`GpuOptions::weigh`). The report gives them, for a levels
/// file to aim at, and `own_levels` reads them. No texel of `b` reads them.
#[allow(clippy::type_complexity)]
fn original_levels(
    maps: &[Stored],
    points: &[Point],
    counted: &[usize],
    stored_at: &dyn Fn(&Point) -> Vec3,
) -> std::collections::BTreeMap<String, (Vec3, usize, f32, f32)> {
    let (rooms, room_of_map) = room_numbers(maps);
    let mut sums: Vec<Option<(Vec3, usize, f32, f32)>> = vec![None; rooms.len()];
    for &i in counted {
        let room = sums[room_of_map[points[i].map()]].get_or_insert((Vec3::ZERO, 0, 0.0, 0.0));
        let stored = stored_at(&points[i]);
        room.0 += stored;
        room.1 += 1;
        room.2 += luma(stored) * luma(stored);
        room.3 += luma(stored);
    }
    (rooms.into_iter().zip(sums))
        .filter_map(|(room, sums)| sums.map(|sums| (room, sums)))
        .collect()
}

/// Each room's aim under `GpuOptions::levels_of`, by its name in lower
/// case, as a first bake's log and a levels file would give it. The level
/// is rounded to the four decimals the log prints. It is then times the
/// share, at most the ceiling, and rounded to the four decimals of a levels
/// file (`studio_core::levels::levels_from_log` and `write_levels`).
#[allow(clippy::type_complexity)]
fn own_levels(
    levels_of: &LevelsOf,
    original: &std::collections::BTreeMap<String, (Vec3, usize, f32, f32)>,
    live: &[(String, f32)],
) -> std::collections::BTreeMap<String, f32> {
    let levels: Vec<(String, f32)> = match levels_of.of {
        LevelKind::Original => (original.iter())
            .map(|(name, (sum, texels, _, _))| (name.clone(), luma(*sum / *texels as f32)))
            .collect(),
        LevelKind::Lit => (original.iter())
            .map(|(name, (_, _, squares, lumas))| (name.clone(), squares / lumas.max(1e-9)))
            .collect(),
        LevelKind::Live => live.to_vec(),
    };
    let rounded = |level: f32| format!("{level:.4}").parse::<f32>().unwrap_or(level);
    (levels.into_iter())
        .filter(|(name, _)| !name.contains(' '))
        .map(|(name, level)| {
            let aimed = levels_of.share * rounded(level);
            let aimed = levels_of.ceiling.map_or(aimed, |most| aimed.min(most));
            (name.to_ascii_lowercase(), rounded(aimed))
        })
        .collect()
}

/// The stated levels of `GpuOptions::levels`, by room.
fn read_levels(path: Option<&Path>) -> Result<HashMap<String, f32>, String> {
    let Some(path) = path else {
        return Ok(HashMap::new());
    };
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut levels = HashMap::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let mut words = line.split_whitespace();
        let (Some(room), Some(level)) = (words.next(), words.next().and_then(|w| w.parse().ok()))
        else {
            return Err(format!("{}: {line}: give a room and a level", path.display()));
        };
        levels.insert(room.to_ascii_lowercase(), level);
    }
    Ok(levels)
}

/// Scales each room's light from the lights (`added`) so that the room's
/// mean stored level is its `target`, within the `range`. A room is the
/// lightmaps that share its name before `_lm`. With no range, every scale
/// is 1 and only the levels are reported.
fn room_levels(
    maps: &[Stored],
    points: &[Point],
    (counted, weights): (&[usize], &[f32]),
    (base, added): (&[Vec3], &[Vec3]),
    target: &(dyn Fn(&[usize]) -> f32 + Sync),
    range: Option<(f32, f32)>,
    level: &(dyn Fn(Vec3) -> Vec3 + Sync),
) -> RoomLevels {
    let by_room = texels_by_room(maps, points, counted);
    // A room with more than a thread's share of the texels is worked out on
    // all threads, one such room after the other. The other rooms take a
    // thread each, side by side. A mean's terms are added up in the texels'
    // order, so the sums are those of one texel after the other.
    let threads = crate::room_light_fit::threads();
    let share = counted.len() / threads.max(1);
    let work = |(name, texels): (&String, &Vec<usize>), threads_of_room: usize| {
        let weight = texels.iter().map(|&i| weights[i]).sum::<f32>().max(1e-9);
        let mean = |k: f32| {
            let terms =
                crate::room_light_fit::parallel_on((threads_of_room, 256), texels.len(), |t| {
                    let i = texels[t];
                    weights[i] * luma(level(base[i] + added[i] * k))
                });
            terms.into_iter().sum::<f32>() / weight
        };
        let live_mean = target(texels);
        let scale = if let Some((least, most)) = range {
            let (mut low, mut high) = (least, most);
            if mean(high) <= live_mean {
                high
            } else if mean(low) >= live_mean {
                low
            } else {
                for _ in 0..30 {
                    let middle = 0.5 * (low + high);
                    if mean(middle) < live_mean {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                0.5 * (low + high)
            }
        } else {
            1.0
        };
        RoomLevel {
            name: name.clone(),
            texels: texels.len(),
            target: live_mean,
            before: mean(1.0),
            after: mean(scale),
            scale,
        }
    };
    let by_room: Vec<(&String, &Vec<usize>)> = by_room.iter().collect();
    let large = |room: usize| by_room[room].1.len() > share;
    let small = crate::room_light_fit::parallel_on((threads, 1), by_room.len(), |room| {
        (!large(room)).then(|| work(by_room[room], 1))
    });
    let rooms: Vec<RoomLevel> = (small.into_iter().enumerate())
        .map(|(room, level)| level.unwrap_or_else(|| work(by_room[room], threads)))
        .collect();
    let scale_of_room: HashMap<String, f32> = rooms
        .iter()
        .map(|room| (room.name.clone(), room.scale))
        .collect();
    let scale = (maps.iter())
        .map(|map| scale_of_room.get(&room_name(map)).copied().unwrap_or(1.0))
        .collect();
    RoomLevels { rooms, scale }
}

/// Prints, for the texels within `radius` of `at`, what each light gives
/// them and whether a ray from the texel reaches the light's nearest place,
/// with the mesh that blocks it.
fn probe(
    maps: &[Stored],
    facts: &[super::Facts],
    names: &[String],
    level: &Level<super::Corners>,
    points: &[Point],
    lights: &[Fitted],
    (at, radius): (Vec3, f32),
) {
    let mut near: Vec<(f32, usize)> = (points.iter().enumerate())
        .filter(|(_, point)| point.inside)
        .map(|(i, point)| (point.at.distance(at), i))
        .filter(|(d, _)| *d <= radius)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    outln!("probe at {at} within {radius} m: {} texels", near.len());
    // What the six rays along the axes from the probe's place meet, and
    // where the texel that place reads in its lightmap lies. A texel that
    // lies far from where the ray met its surface is shared by two places
    // of the lightmap's layout.
    let claimed: HashMap<(usize, usize), usize> = (points.iter().enumerate())
        .map(|(i, point)| ((point.map(), point.texel()), i))
        .collect();
    for direction in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
        let Some((surface, t, u, v)) = level.first_hit_at(at, direction, 5.0) else {
            continue;
        };
        let fact = &facts[surface];
        let hit = at + direction * t;
        let read = fact.map.map(usize::from).map(|map| {
            let stored = &maps[map];
            let uv = fact.uv[0] * (1.0 - u - v) + fact.uv[1] * u + fact.uv[2] * v;
            let (w, h) = ((stored.width * stored.scale) as i64, (stored.height * stored.scale) as i64);
            let x = ((uv.x * w as f32).floor() as i64).rem_euclid(w);
            let y = ((uv.y * h as f32).floor() as i64).rem_euclid(h);
            (map, (y * w + x) as usize)
        });
        let owner = read.and_then(|key| claimed.get(&key));
        outln!(
            "  ray {direction} meets {} at {hit:.3} ({t:.2} m), lightmap {}, texel {}, whose place is {}",
            names[fact.mesh as usize],
            read.map_or("none".to_string(), |(map, _)| maps[map].name.clone()),
            read.map_or(0, |(_, texel)| texel),
            owner.map_or("nowhere".to_string(), |&i| format!(
                "{:.3}, {:.2} m from the hit",
                points[i].at,
                points[i].at.distance(hit)
            )),
        );
    }
    // One line for each texel: what the lights give it, and how much of that
    // reaches it past the rooms' surfaces.
    for &(_, i) in &near {
        let point = &points[i];
        let (mut given, mut reached) = (0.0f32, 0.0f32);
        for light in lights {
            let gives = luma(light.gives(point.at, point.shading()));
            if gives < 1e-4 {
                continue;
            }
            given += gives;
            let way = light.nearest(point.at) - point.at;
            let far = way.length();
            if far <= SHORT + LIFT || level.first_hit(point.at, way / far, far - SHORT).is_none() {
                reached += gives;
            }
        }
        let mesh = level
            .first_hit(point.at, -point.normal, 0.1)
            .map_or("?", |(surface, _)| names[facts[surface].mesh as usize].as_str());
        outln!(
            "  texel {} of {} at {:.3} normal {:.2} on {mesh}: gives {given:.3}, reaches {reached:.3}",
            point.texel(),
            maps[point.map()].name,
            point.at,
            point.normal,
        );
    }
    // Every few texels in full, so the list spreads over the whole radius.
    let step = (near.len() / 16).max(1);
    for &(_, i) in near.iter().step_by(step).take(16) {
        let point = &points[i];
        outln!(
            "texel {} of {} at {:.3} normal {:.2} shading {:?}",
            point.texel(),
            maps[point.map()].name,
            point.at,
            point.normal,
            point.shading().map(|n| format!("{n:.2}")),
        );
        // The mesh under the texel: the nearest triangle straight behind it.
        if let Some((surface, t)) = level.first_hit(point.at, -point.normal, 0.1) {
            outln!("  on {} ({t:.3} m behind)", names[facts[surface].mesh as usize]);
        }
        for (index, light) in lights.iter().enumerate() {
            let given = light.gives(point.at, point.shading());
            if given.max_element() < 1e-3 {
                continue;
            }
            let target = light.nearest(point.at);
            let way = target - point.at;
            let far = way.length();
            let facing = point.normal.dot(way / far.max(1e-4));
            let blocker = level.first_hit(point.at, way / far.max(1e-4), far);
            outln!(
                "  light {index} at {:.2} colour {:.3} radius {} half {:.2} aim {:.2} cone {}: gives {:.4}, {far:.2} m away, normal against it {facing:.2}, {}",
                light.at,
                light.colour,
                light.radius,
                light.half,
                light.aim,
                light.cone,
                luma(given),
                match blocker {
                    Some((surface, t)) => format!(
                        "blocked at {t:.2} m by {}{}",
                        names[facts[surface].mesh as usize],
                        if t > far - SHORT { " (within the last 0.35 m, ignored)" } else { "" }
                    ),
                    None => "reached".into(),
                }
            );
        }
    }
}

/// Where the lights' light goes on a sample of the texels, as shares of
/// the light they give without shadows.
struct Losses {
    texels: usize,
    reached: f32,
    /// The light comes from behind the texel's own surface.
    behind: f32,
    /// A glowing surface, a lamp's glass, blocks the ray.
    glowing: f32,
    /// Any other surface blocks the ray.
    other: f32,
}

/// Measures `Losses` on every 64th texel, on the CPU, with one ray to each
/// light's nearest place.
/// The box that the rays this bake casts on the CPU stay inside, with a
/// metre to spare. `points` casts from each new texel's place on its
/// triangle to its place on the triangle's plane. `losses` casts from a
/// texel toward a place on a light. So the box holds the texels' places and
/// the lights' ends.
///
/// The grid of `Level` covers only this box. Inside it, the grid's cells
/// list the same triangles as a grid over every triangle, so each ray meets
/// what it met before. The grid over every triangle was too large for
/// 201tel. Its triangles span a box 3.4 km wide, and the bake filled 15 GB
/// of memory with cells of 2 metres in its first minutes and never
/// finished (23 November 2026). Its texels and lights span 1.9 km.
fn claims_box(claims: &super::Claims) -> (Vec3, Vec3) {
    (claims.iter().flatten())
        .flat_map(|(_, claim)| [claim.at, claim.anchor])
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(least, most), p| {
            (least.min(p), most.max(p))
        })
}

/// The rays' box: the box round the texels (`claims_box`) and the lights'
/// ends, with a metre to spare. The least and the most of each axis are
/// the same in any order, so this is the box of the texels and the lights
/// together.
fn with_lights((least, most): (Vec3, Vec3), lights: &[Fitted]) -> (Vec3, Vec3) {
    let spare = Vec3::ONE;
    let ends = (lights.iter()).flat_map(|light| [light.at - light.way * light.half, light.at + light.way * light.half]);
    let (least, most) = ends.fold((least, most), |(least, most), p| (least.min(p), most.max(p)));
    (least - spare, most + spare)
}

fn losses(facts: &[super::Facts], level: &Level<super::Corners>, points: &[Point], grid: &LightGrid) -> Losses {
    let sample: Vec<usize> = (0..points.len()).step_by(64).filter(|&i| points[i].inside).collect();
    let each: Vec<[f32; 4]> = super::parallel(sample.len(), |k| {
        let point = &points[sample[k]];
        let cell = (point.at / LIGHT_CELL).floor().as_ivec3();
        let mut shares = [0.0f32; 4];
        for &index in grid.cells.get(&cell).into_iter().flatten() {
            let light = &grid.lights[index as usize];
            let given = luma(light.gives(point.at, point.shading()));
            if given < 1e-4 {
                continue;
            }
            let way = light.nearest(point.at) - point.at;
            let far = way.length();
            let toward = way / far.max(1e-4);
            let slot = if point.normal.dot(toward) <= 0.0 {
                1
            } else if far <= SHORT + LIFT {
                0
            } else {
                match level.first_hit(point.at, toward, far - SHORT) {
                    None => 0,
                    Some((surface, _)) if facts[surface].glow.max_element() > 0.0 => 2,
                    Some(_) => 3,
                }
            };
            shares[slot] += given;
        }
        shares
    });
    let total: [f32; 4] = each.iter().fold([0.0; 4], |sum, s| std::array::from_fn(|k| sum[k] + s[k]));
    let all = total.iter().sum::<f32>().max(1e-9);
    Losses {
        texels: sample.len(),
        reached: total[0] / all,
        behind: total[1] / all,
        glowing: total[2] / all,
        other: total[3] / all,
    }
}

/// The places on each light's lamp that its shadow rays aim at, and which
/// triangles are a lamp's glass.
struct Lamps {
    /// `SAMPLES` places for each light, with how far short of each a shadow
    /// ray stops in `w`.
    points: Vec<[f32; 4]>,
    /// Whether each triangle is the glass of a lamp. The glass glows, and
    /// it casts no shadow on the lights: it is where their light comes from.
    glass: Vec<bool>,
    /// How many lights have glass.
    on_glass: usize,
}

/// A small generator of random numbers from 0 to 1, the same on every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
}

/// The distance from `p` to the segment from `a` to `b`.
fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let t = if ab.length_squared() > 1e-12 {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// Finds each light's lamp and the places on it. A light's glass is the
/// glowing mesh nearest its lamp, within `LAMP_NEAR`: those of its triangles
/// whose corners all lie within `LAMP_REACH` of the lamp.
/// The places are spread over the glass by area, each lifted toward the
/// light. A light with no glass takes places on a strip along its length,
/// on a disc across the way it shines, or in a ball, all `LAMP` across, and
/// its rays stop `SHORT` short of them.
fn lamps(
    lights: &[Fitted],
    surfaces: &[super::Corners],
    facts: &[super::Facts],
) -> Lamps {
    let glowing: Vec<usize> = (0..facts.len())
        .filter(|&t| facts[t].glow.max_element() > 0.0)
        .collect();
    let each: Vec<(Vec<[f32; 4]>, Vec<usize>)> = super::parallel(lights.len(), |index| {
        let light = &lights[index];
        let back = light.aim * OFF;
        let (a, b) = (
            light.at - light.way * light.half - back,
            light.at + light.way * light.half - back,
        );
        // The glowing triangle nearest the lamp, and the triangles of its
        // mesh near the lamp. A glowing strip that runs past the lamp is
        // another mesh, so it is left out.
        let gap = |t: usize| {
            let [p, q, r] = surfaces[t];
            [p, q, r, (p + q + r) / 3.0]
                .iter()
                .map(|corner| to_segment(*corner, a, b))
                .fold(f32::MAX, f32::min)
        };
        let nearest = (glowing.iter().copied())
            .map(|t| (gap(t), t))
            .filter(|(d, _)| *d <= LAMP_NEAR)
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let mine: Vec<usize> = match nearest {
            None => Vec::new(),
            Some((_, first)) => (glowing.iter().copied())
                .filter(|&t| {
                    facts[t].mesh == facts[first].mesh
                        && (surfaces[t].iter())
                            .all(|corner| to_segment(*corner, a, b) <= LAMP_REACH)
                })
                .collect(),
        };
        let mut random = Random(index as u64 * 0x9e37_79b9 + 17);
        let count = SAMPLES as usize;
        let mut places = Vec::with_capacity(count);
        if !mine.is_empty() {
            let areas: Vec<f32> = (mine.iter())
                .map(|&t| {
                    let [p, q, r] = surfaces[t];
                    0.5 * (q - p).cross(r - p).length()
                })
                .collect();
            let total: f32 = areas.iter().sum();
            for k in 0..count {
                // One place in each of `count` even parts of the glass's area.
                let pick = (k as f32 + random.next()) / count as f32 * total;
                let mut sum = 0.0;
                let mut chosen = mine.len() - 1;
                for (n, area) in areas.iter().enumerate() {
                    sum += area;
                    if pick <= sum {
                        chosen = n;
                        break;
                    }
                }
                let t = mine[chosen];
                let [p, q, r] = surfaces[t];
                let (mut u, mut v) = (random.next(), random.next());
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let place = p + (q - p) * u + (r - p) * v;
                let normal = facts[t].normal;
                let toward = if normal.dot(light.at - place) >= 0.0 {
                    normal
                } else {
                    -normal
                };
                places.push(four(place + toward * GLASS_LIFT, GLASS_SHORT));
            }
        } else {
            for k in 0..count {
                let along = (k as f32 + random.next()) / count as f32;
                let turn = std::f32::consts::TAU * random.next();
                let place = if light.half > 0.0 {
                    let (side, up) = super::across(light.way);
                    let off = 0.35 * LAMP * random.next().sqrt();
                    light.at
                        + light.way * ((2.0 * along - 1.0) * light.half)
                        + (side * turn.cos() + up * turn.sin()) * off
                } else if light.aim.length_squared() > 0.5 {
                    let (side, up) = super::across(light.aim);
                    light.at + (side * turn.cos() + up * turn.sin()) * (LAMP * along.sqrt())
                } else {
                    let z = 2.0 * along - 1.0;
                    let ring = (1.0 - z * z).max(0.0).sqrt();
                    light.at
                        + Vec3::new(ring * turn.cos(), ring * turn.sin(), z)
                            * (LAMP * random.next().cbrt())
                };
                places.push(four(place, SHORT));
            }
        }
        (places, mine)
    });
    let mut glass = vec![false; facts.len()];
    let mut points = Vec::with_capacity(lights.len() * SAMPLES as usize);
    let mut on_glass = 0;
    for (places, mine) in each {
        points.extend(places);
        on_glass += usize::from(!mine.is_empty());
        for t in mine {
            glass[t] = true;
        }
    }
    Lamps {
        points,
        glass,
        on_glass,
    }
}

/// The side of a cell of the smoothings' table (`layers::Cells`), in metres.
const PLACE_CELL: f32 = 0.5;
/// The widest a smoothing reaches (metres).
const PLACE_REACH: f32 = 1.0;
