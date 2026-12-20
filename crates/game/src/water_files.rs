//! The water system's files: the game-wide water map and an area's own
//! water file.
//!
//! The water map is `water/materials.toml`, from the latest mod folder that
//! has one. It gives each original texture that is water, or that looks like
//! water but is not, a role and a liquid:
//!
//! ```toml
//! [texture.lun_water01]
//! role = "sea"
//! liquid = "sea_tropical"
//!
//! [texture.plc_frcdist01]
//! role = "not_water"
//!
//! [emitter.lun_waves]
//! role = "shore_wave"
//!
//! [liquid.sea_tropical]
//! absorption = [0.42, 0.075, 0.04]
//! preset = "tropical_beach"
//!
//! [preset.tropical_beach.sea]
//! wind_speed = 6.0
//!
//! [preset.tropical_beach.shore]
//! foam_linger_s = 5.0
//! ```
//!
//! An area's water file is `water/<area>.toml`. It names the preset of the
//! area's sea and shore, overrides any of their numbers, and may give a
//! texture another role or liquid in this area alone:
//!
//! ```toml
//! preset = "tropical_beach"
//!
//! [sea]
//! swell_dir = 200.0
//!
//! [texture.lun_sea01]
//! role = "not_water"
//! ```
//!
//! The `[fall]` tables of both files belong to the falls (`game_water`'s
//! `fall` module), which read them as they are.
//!
//! The system runs in an area only when these files give it something to
//! draw there: an area file, or a role in the map for one of the area's
//! textures. Without them kjk draws water as before.

use std::collections::BTreeMap;

use serde::Deserialize;

/// What an original texture is to the water system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Open water that fills the horizon: a sea, an ocean or a large lake.
    Sea,
    /// The strip of mesh along a waterline that fades from sand to water.
    Shore,
    River,
    Fall,
    Pool,
    Puddle,
    /// A coloured or murky liquid, such as acid or a swamp.
    Liquid,
    /// A frozen crust or corroded solid resting on a liquid, such as
    /// Korriban's frozen acid stepping stones.
    LiquidSolid,
    /// A painted shoreline or waterline band over a liquid edge, such as
    /// Dxun's swamp bank band.
    WaterlineBand,
    Tank,
    WindowToWater,
    UnderwaterBackdrop,
    /// A texture that the water signals would take for water but is not,
    /// such as a force field or a painted sea floor.
    NotWater,
}

impl Role {
    /// Whether a mesh with this role is part of a body of water.
    pub fn is_body(self) -> bool {
        matches!(
            self,
            Role::Sea | Role::Shore | Role::River | Role::Pool | Role::Liquid
        )
    }
}

/// Whether a mesh whose texture has `role` in the water files is drawn as an
/// opaque sea. Without a role, `by_signals` decides: in an area with water
/// data, the TXI's water fields alone (`surface::is_opaque_water_by_fields`),
/// and without water data, kjk main's own rule (`surface::is_opaque_water`).
pub fn is_opaque_sea(role: Option<Role>, by_signals: bool) -> bool {
    match role {
        Some(Role::Sea) => true,
        Some(_) => false,
        None => by_signals,
    }
}

/// Whether a mesh whose texture has `role` in the water files is drawn as a
/// shore strip. Without a role, `by_signals` decides: in an area with water
/// data nothing but the map makes a shore, and without water data kjk
/// main's own rule (`surface::is_shore_water`) decides.
pub fn is_shore(role: Option<Role>, by_signals: bool) -> bool {
    match role {
        Some(Role::Shore) => true,
        Some(_) => false,
        None => by_signals,
    }
}

/// What an original emitter's texture is to the water system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmitterRole {
    ShoreWave,
    Spray,
    SplashRing,
    Jet,
    Bubbles,
    Drip,
}

/// One texture's entry in the water map or an area file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureEntry {
    pub role: Role,
    /// The liquid's name in the map's `[liquid.<name>]` tables.
    #[serde(default)]
    pub liquid: Option<String>,
    /// For a sea whose texture paints its depth, as Lehon's painted sea
    /// does (navy where deep, teal where shallow): the depth in metres at
    /// the darkest paint and at the lightest, among every texture that has
    /// this entry. The field takes it where it is less than the depth to
    /// the rooms' floor.
    #[serde(default)]
    pub paint_depth: Option<[f32; 2]>,
    /// A factor on the opacity of a painted waterline band under Enhanced
    /// lighting, from 0 to 1.
    #[serde(default = "full_opacity")]
    pub opacity: f32,
}

/// One emitter texture's entry in the water map.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmitterEntry {
    pub role: EmitterRole,
    /// Whether the water system draws this emitter's job itself and hides
    /// the original emitter under Enhanced lighting. The original stays when
    /// this is false, even an original wave sprite, which kjk hides under
    /// modern water when the map does not name it.
    #[serde(default)]
    pub replace: bool,
    /// A factor on the opacity of an original wave sprite kept over the new
    /// water under Enhanced lighting, from 0 to 1. Classic lighting draws
    /// the sprite as the original does.
    #[serde(default = "full_opacity")]
    pub opacity: f32,
}

fn full_opacity() -> f32 {
    1.0
}

/// Where a liquid takes its colour from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColourFrom {
    /// The lower half and the horizon of the texture's cube map, for clear
    /// water.
    #[default]
    CubeMap,
    /// The diffuse texture, for a murky or coloured liquid.
    Diffuse,
    /// The liquid's own `colour`.
    Given,
}

/// A liquid: the numbers of one kind of water or other liquid. A number
/// that a liquid leaves out takes its default.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Liquid {
    /// How much of the red, green and blue light one metre of the liquid
    /// absorbs, per metre.
    pub absorption: [f32; 3],
    /// Where the liquid's deep colour comes from.
    pub colour_from: ColourFrom,
    /// The deep colour in sRGB from 0 to 1, when `colour_from` is `given`.
    pub colour: [f32; 3],
    /// How much brighter or darker than the original's colour the deep
    /// water is drawn, as a factor.
    pub colour_gain: f32,
    /// How much the colour taken from the original moves toward its own
    /// grey, from 0 (kept) to 1 (grey).
    pub colour_grey: f32,
    /// The colour of the floor seen through shallow water, in sRGB from 0 to
    /// 1, when no texture of the floor gives one.
    pub bed_colour: [f32; 3],
    /// How rough the surface is between the waves, from 0 (a mirror) to 1.
    pub roughness: f32,
    /// How strongly the surface reflects, as a factor of water's Fresnel.
    pub reflect: f32,
    /// The colour of its foam, in sRGB from 0 to 1.
    pub foam_colour: [f32; 3],
    /// How strongly the original's flip-book ripples stay on the surface,
    /// from 0 to 1.
    pub ripples: f32,
    /// How bright the light under the crests is, from 0 to 1.
    pub crest_light: f32,
    /// The colour of the light under the crests, in sRGB from 0 to 1.
    pub crest_colour: [f32; 3],
    /// How bright the sun's caustics are on the floor under shallow water,
    /// from 0 (none) to 1.
    pub caustics: f32,
    /// The share of the cube map the surface reflects even when seen from
    /// straight above, from 0 (water's own Fresnel) to 1 (the cube map
    /// alone, as the original draws it).
    pub mirror: f32,
    /// How bright the sun's glints on the waves are, as a factor: 1 for a
    /// clear sky, less under haze or cloud.
    pub glints: f32,
    /// How much lighter the water is where a ripple faces the eye, and
    /// darker where it faces away, as a factor of the ripple's tilt toward
    /// the eye. It lets the ripples of a dull, silty lake show where it
    /// reflects little, as Telos's does. 0 leaves the water as its Fresnel
    /// alone draws it.
    pub ripple_light: f32,
    /// The colour of the sky the water reflects, in sRGB from 0 to 1, in
    /// place of its cube map, for a lake whose cube map is darker than the
    /// sky the original shows over it, as Telos's is.
    pub sky_colour: Option<[f32; 3]>,
    /// The colour thin water sends back, in sRGB from 0 to 1, such as
    /// Lehon's milky turquoise. None keeps the deep colour at every depth.
    pub shallow_colour: Option<[f32; 3]>,
    /// The depth over which the shallow colour turns to the deep one, in
    /// metres.
    pub shallow_m: f32,
    /// The preset of the sea and the shore that a body of this liquid takes
    /// when its area names none.
    pub preset: Option<String>,
    /// How fast a river of this liquid flows, in metres a second. Its waves
    /// and foam run downstream at this speed. 0 for still water.
    pub current_mps: f32,
    /// The way the current runs on the mesh, as shares along the original
    /// texture's U and V: `[0, -1]` runs toward lower V, as a texture whose
    /// V scroll grows moves.
    pub current_way: [f32; 2],
    /// How strongly the original texture's ripples show on a river with a
    /// current, as dark and light flecks running with the original's own
    /// scroll, from 0 (none) to 1.
    pub current_ripples: f32,
    /// How murky or opaque the liquid's body is, from 0 (clear Beer-Lambert
    /// medium) to 1 (fully opaque suspended or molten fluid).
    pub murk: f32,
    /// Strength of screen-space refraction distortion on submerged surfaces.
    pub refract: f32,
    /// Colour of suspended particulates or subsurface scatter inside the
    /// liquid, in sRGB from 0 to 1. Defaults to the liquid's deep colour.
    pub scatter_colour: Option<[f32; 3]>,
    /// Depth over which a liquid feathers softly into shallow edges and
    /// banks, in metres.
    pub edge_fade_m: f32,
    /// Share of the original diffuse texture's tonal variation preserved in
    /// the liquid body, from 0 to 1.
    pub diffuse_keep: f32,
    /// How thick the liquid is, from 0 (watery) to 1 (heavy magma or sludge).
    /// Higher values slow ripples, damp fine chop, and round wave slopes.
    pub viscosity: f32,
    /// Amplitude factor on the liquid's procedural ripples and swells.
    pub wave_scale: f32,
    /// Characteristic wavelength of the liquid's procedural ripples, in metres.
    pub wave_length_m: f32,
    /// Override flow speed in metres per second. Zero uses the mesh's own UV
    /// scroll speed when present, or a calm drift otherwise.
    pub flow_mps: f32,
    /// Organic swirling turbulence in the flow, from 0 (laminar) to 1 (roiling).
    pub flow_jitter: f32,
    /// Self-emission strength of the liquid surface (HDR, feeds bloom).
    pub glow: f32,
    /// Colour of the liquid's self-emission in sRGB from 0 to 1. Defaults to
    /// the liquid's deep colour.
    pub glow_colour: Option<[f32; 3]>,
    /// Convective brightness variation across veins, currents, and bubbles,
    /// from 0 to 1.
    pub glow_pulse: f32,
    /// Strength of bounce light cast onto surrounding walls, rocks, and banks.
    pub light_strength: f32,
    /// Reach of the liquid's bounce light on surrounding surfaces, in metres.
    pub light_reach_m: f32,
    /// Density and prominence of rising, swelling, and popping surface bubbles,
    /// from 0 (none) to 1 (actively boiling).
    pub bubbles: f32,
    /// Typical surface bubble diameter in metres.
    pub bubble_size_m: f32,
    /// Speed multiplier on the bubble rise and pop cycle.
    pub bubble_speed: f32,
    /// Coverage of floating scum, algae, froth film, or cooling rock crust,
    /// from 0 (clean) to 1 (heavily covered).
    pub film: f32,
    /// Colour of the floating film, scum, or crust in sRGB from 0 to 1.
    pub film_colour: [f32; 3],
    /// Roughness of the floating film, scum, or crust, from 0 to 1.
    pub film_roughness: f32,
    /// Spatial scale of the film patches or crust plates, in metres.
    pub film_scale_m: f32,
    /// How strongly the film gathers near banks and obstacles, from -1 to 1.
    pub film_edge_bias: f32,
    /// How strongly the film or crust masks out internal glow, from 0 to 1.
    pub film_blocks_glow: f32,
    /// Strength of bubbling froth or hot meniscus where the liquid meets banks,
    /// rocks, pillars, and objects, from 0 to 1.
    pub contact_foam: f32,
    /// Width of the contact froth or meniscus band in metres.
    pub contact_foam_m: f32,
    /// Strength of thin-film interference rainbow sheen (such as oil), from 0
    /// to 1.
    pub iridescence: f32,
    /// Base thin-film optical thickness in nanometres for iridescence.
    pub iridescence_nm: f32,
    /// Strength of slow raindrop rings on outdoor liquids, from 0 to 1.
    pub rain_ripples: f32,
    /// Whether a river's raindrop rings stay in place in the world instead
    /// of drifting with the current, which stretches them into stripes
    /// along a bank. Fixed rings also get small impacts between them near
    /// the camera, and a rim that catches the sky.
    pub rain_in_world: bool,
    /// Density of rising GPU mist, steam, or fume puffs over the liquid, from
    /// 0 (none) to 1.
    pub fumes: f32,
    /// Colour of rising fumes or steam in sRGB from 0 to 1.
    pub fume_colour: Option<[f32; 3]>,
    /// Upward drift speed of rising fumes in metres per second.
    pub fume_rise: f32,
    /// Diameter of rising fume puffs in metres.
    pub fume_size_m: f32,
    /// Self-lit share of rising fumes, from 0 to 1.
    pub fume_glow: f32,
    /// Strength of pale crystalline frost and rime on a `liquid_solid` resting
    /// on this liquid, from 0 to 1.
    pub solid_frost: f32,
    /// Colour of frost and rime on a `liquid_solid` in sRGB from 0 to 1.
    pub solid_frost_colour: [f32; 3],
    /// Voronoi crystal facet scale on a `liquid_solid`, in metres.
    pub solid_crystal_m: f32,
    /// How strongly the liquid's glow and colour shine through a `liquid_solid`
    /// and its fissures, from 0 to 1.
    pub solid_translucency: f32,
    /// Bubbling corrosion rim where the liquid wets and eats at a `liquid_solid`,
    /// from 0 to 1.
    pub solid_fizz: f32,
    /// Strength of flow-carried foam ribbons, rapids aeration, and downstream
    /// wake streaks on a river (`Role::River`), from 0 to 1.
    pub river_foam: f32,
    /// Strength of upstream bow waves and downstream V-wakes where a river
    /// flows round rocks, islands, and bridge piers, from 0 to 1.
    pub wake_strength: f32,
    /// Strength of fine aerated lace along fast-moving river banks and walls,
    /// from 0 to 1.
    pub bank_foam: f32,
}

impl Default for Liquid {
    fn default() -> Liquid {
        Liquid {
            absorption: [0.45, 0.09, 0.05],
            colour_from: ColourFrom::CubeMap,
            colour: [0.05, 0.25, 0.3],
            colour_gain: 1.0,
            colour_grey: 0.0,
            bed_colour: [0.75, 0.7, 0.58],
            roughness: 0.04,
            reflect: 1.0,
            foam_colour: [0.95, 0.97, 0.96],
            ripples: 0.25,
            crest_light: 0.5,
            crest_colour: [0.2, 0.75, 0.65],
            caustics: 0.1,
            mirror: 0.0,
            glints: 1.0,
            ripple_light: 0.0,
            sky_colour: None,
            shallow_colour: None,
            shallow_m: 2.0,
            preset: None,
            current_mps: 0.0,
            current_way: [0.0, -1.0],
            current_ripples: 0.0,
            murk: 0.0,
            refract: 0.04,
            scatter_colour: None,
            edge_fade_m: 0.15,
            diffuse_keep: 0.0,
            viscosity: 0.2,
            wave_scale: 1.0,
            wave_length_m: 2.0,
            flow_mps: 0.0,
            flow_jitter: 0.15,
            glow: 0.0,
            glow_colour: None,
            glow_pulse: 0.2,
            light_strength: 0.0,
            light_reach_m: 6.0,
            bubbles: 0.0,
            bubble_size_m: 0.14,
            bubble_speed: 1.0,
            film: 0.0,
            film_colour: [0.25, 0.30, 0.16],
            film_roughness: 0.65,
            film_scale_m: 2.5,
            film_edge_bias: 0.4,
            film_blocks_glow: 0.5,
            contact_foam: 0.0,
            contact_foam_m: 0.45,
            iridescence: 0.0,
            iridescence_nm: 420.0,
            rain_ripples: 0.0,
            rain_in_world: false,
            fumes: 0.0,
            fume_colour: None,
            fume_rise: 0.5,
            fume_size_m: 1.8,
            fume_glow: 0.3,
            solid_frost: 0.7,
            solid_frost_colour: [0.82, 0.94, 0.78],
            solid_crystal_m: 0.55,
            solid_translucency: 0.8,
            solid_fizz: 0.7,
            river_foam: 0.35,
            wake_strength: 0.75,
            bank_foam: 0.25,
        }
    }
}

/// How ground the water keeps wet looks, such as the rock round a fall:
/// the water map's `[wet]` table, with an area file's `[wet]` over it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wet {
    /// The share of its dry colour soaked ground keeps, from 0 to 1.
    pub colour: f32,
    /// The share of its dry roughness soaked ground keeps, from 0 to 1: the
    /// less, the more it glistens with the sky's reflection.
    pub roughness: f32,
    /// The height above a wet place's base over which its wetness tapers
    /// to none, in metres, such as a pillar wet at its foot and dry at its
    /// tip. 0 keeps the wetness at every height.
    pub rise_m: f32,
}

impl Default for Wet {
    fn default() -> Wet {
        Wet {
            colour: 0.7,
            roughness: 0.2,
            rise_m: 0.0,
        }
    }
}

/// The state of a sea: its wind waves and its swell.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sea {
    /// The wind's speed 10 m above the water, in metres a second.
    pub wind_speed: f32,
    /// How far the wind has blown over open water, in kilometres.
    pub fetch_km: f32,
    /// How much the wind waves keep to the wind's direction, from 1 (a wide
    /// spread) to 32 (narrow).
    pub spread: f32,
    /// The swell's height from trough to crest in deep water, in metres.
    pub swell_height: f32,
    /// The swell's period, in seconds.
    pub swell_period: f32,
    /// The direction the swell travels toward, in degrees counterclockwise
    /// from the game's +X axis. The shore's own direction is used when this
    /// is left out.
    pub swell_dir: Option<f32>,
    /// The depth of the open water, in metres, which damps the waves of a
    /// shallow sea (the TMA spectrum).
    pub depth_m: f32,
    /// How large the waves are against the spectrum's own height, as a
    /// factor.
    pub wave_scale: f32,
    /// How fast the waves run against the real dispersion, as a factor.
    pub wave_speed: f32,
    /// How much the open sea's crests break into whitecaps, as a factor of
    /// the measured whitecap coverage for the wind speed.
    pub whitecaps: f32,
    /// A factor on the height of each of the three bands of waves: those
    /// longer than 3.9 m, those from 1 m to 3.9 m, and those shorter than
    /// 1 m.
    pub band_gain: [f32; 3],
}

impl Default for Sea {
    fn default() -> Sea {
        Sea {
            wind_speed: 6.0,
            fetch_km: 40.0,
            spread: 6.0,
            swell_height: 0.6,
            swell_period: 9.0,
            swell_dir: None,
            depth_m: 30.0,
            wave_scale: 1.0,
            wave_speed: 1.0,
            whitecaps: 1.0,
            band_gain: [1.0, 1.0, 1.0],
        }
    }
}

/// How the water meets the land.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shore {
    /// A wave breaks when its height reaches this share of the depth.
    pub break_ratio: f32,
    /// How high the swash runs up the beach above the still water, in
    /// metres of height.
    pub run_up_m: f32,
    /// How far the swash may run up the beach at most, in metres along it.
    pub run_up_max_m: f32,
    /// How long the foam of a broken wave lingers, in seconds, until it
    /// fades to a third.
    pub foam_linger_s: f32,
    /// How much foam a broken wave leaves, from 0 to 1.
    pub foam: f32,
    /// How long wet sand takes to dry to a third of its darkness, in
    /// seconds.
    pub dry_s: f32,
    /// How dark and glossy the wet sand gets, from 0 to 1.
    pub wet: f32,
    /// How wide the band of sand that stays wet above the swash is, in
    /// metres along the beach.
    pub wet_band_m: f32,
    /// How strong the foam and the lapping are at the foot of cliffs,
    /// rocks and pylons, from 0 to 1.
    pub collar: f32,
    /// How far from a cliff or pylon its collar of foam reaches, in metres.
    pub collar_m: f32,
    /// How much spray the breaking waves and the collars throw, from 0 to 1.
    pub spray: f32,
    /// The depth at which the waves stop feeling the shore, in metres.
    pub deep_m: f32,
    /// How fast the sea floor drops past the last floor the rooms hold,
    /// in metres of depth per metre out: a gentle beach shelf is about
    /// 0.06, and an ocean at a wall drops at once (2 or more).
    pub shelf: f32,
    /// How strong the surf's own foam clouds are, from 0 to 1: the white
    /// masses each broken wave lays over the shallows and carries up the
    /// swash, which the original drew with wave sprites. 0 draws none.
    pub surf: f32,
    /// How wide one of those foam clouds is, in metres.
    pub surf_m: f32,
    /// How plainly each crest of the swell shows as it travels in, from 0
    /// to 1: a steeper front, a band of light along the crest, and a top
    /// that whitens as it nears an object or steepens toward breaking, so
    /// the eye can follow the wave that surges on an object or breaks on
    /// the beach. 0 draws the swell as before.
    pub swell_show: f32,
}

impl Default for Shore {
    fn default() -> Shore {
        Shore {
            break_ratio: 0.78,
            run_up_m: 0.25,
            run_up_max_m: 3.5,
            foam_linger_s: 5.0,
            foam: 0.8,
            dry_s: 6.0,
            wet: 0.7,
            wet_band_m: 1.5,
            collar: 0.8,
            collar_m: 2.5,
            spray: 0.5,
            deep_m: 12.0,
            shelf: 0.08,
            surf: 0.0,
            surf_m: 5.0,
            swell_show: 0.0,
        }
    }
}

/// A named set of a sea's and a shore's numbers, kept in the water map.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    #[serde(default)]
    pub sea: Option<toml::Table>,
    #[serde(default)]
    pub shore: Option<toml::Table>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct MapToml {
    #[serde(default)]
    texture: BTreeMap<String, TextureEntry>,
    #[serde(default)]
    emitter: BTreeMap<String, EmitterEntry>,
    #[serde(default)]
    liquid: BTreeMap<String, Liquid>,
    #[serde(default)]
    preset: BTreeMap<String, Preset>,
    #[serde(default)]
    wet: Option<toml::Table>,
    #[serde(default)]
    fall: Option<toml::Table>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaToml {
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    sea: Option<toml::Table>,
    #[serde(default)]
    shore: Option<toml::Table>,
    #[serde(default)]
    texture: BTreeMap<String, TextureEntry>,
    #[serde(default)]
    emitter: BTreeMap<String, EmitterEntry>,
    #[serde(default)]
    wet: Option<toml::Table>,
    #[serde(default)]
    fall: Option<toml::Table>,
}

/// The water map and an area's water file, parsed.
#[derive(Clone, Debug, Default)]
pub struct WaterFiles {
    /// The textures' entries by lower-case name, the area's over the map's.
    textures: BTreeMap<String, TextureEntry>,
    /// The emitter textures' entries by lower-case name, the area's over the
    /// map's.
    emitters: BTreeMap<String, EmitterEntry>,
    /// The liquids by name.
    pub liquids: BTreeMap<String, Liquid>,
    /// The area's sea, with the preset's numbers under the area's own.
    pub sea: Sea,
    /// The area's shore, with the preset's numbers under the area's own.
    pub shore: Shore,
    /// The name of the preset the area's sea and shore came from.
    pub preset: Option<String>,
    /// How the ground the water keeps wet looks, the area's numbers over
    /// the map's.
    pub wet: Wet,
    /// Whether the area has a water file of its own.
    pub has_area_file: bool,
    /// The water map's `[fall]` table, which the falls read.
    pub fall: Option<toml::Table>,
    /// The area file's `[fall]` table, which the falls read.
    pub area_fall: Option<toml::Table>,
}

impl WaterFiles {
    /// Parses the water map's text `map` and the area file's text `area`,
    /// either of which may be missing.
    pub fn parse(map: Option<&str>, area: Option<&str>) -> Result<WaterFiles, String> {
        let map: MapToml = match map {
            Some(text) => toml::from_str(text).map_err(|e| format!("water map: {e}"))?,
            None => MapToml::default(),
        };
        let area_toml: Option<AreaToml> = match area {
            Some(text) => Some(toml::from_str(text).map_err(|e| format!("area water file: {e}"))?),
            None => None,
        };
        let lower = |entries: BTreeMap<String, TextureEntry>| {
            entries
                .into_iter()
                .map(|(name, entry)| (name.to_ascii_lowercase(), entry))
        };
        let mut textures: BTreeMap<String, TextureEntry> = lower(map.texture).collect();
        let mut emitters: BTreeMap<String, EmitterEntry> = (map.emitter.into_iter())
            .map(|(name, entry)| (name.to_ascii_lowercase(), entry))
            .collect();
        let liquids = map.liquid;
        let presets = map.preset;
        // An area without its own file takes the empty one.
        let area_toml = area_toml.unwrap_or_else(AreaToml::default);
        let has_area_file = area.is_some();
        textures.extend(lower(area_toml.texture));
        emitters.extend(
            (area_toml.emitter.into_iter()).map(|(name, entry)| (name.to_ascii_lowercase(), entry)),
        );
        for (name, entry) in &textures {
            if let Some(liquid) = &entry.liquid
                && !liquids.contains_key(liquid)
            {
                return Err(format!(
                    "texture {name} names the liquid {liquid}, which the water map does not have"
                ));
            }
        }
        // The area's preset, or the one its sea's liquid names.
        let preset = area_toml.preset.clone().or_else(|| {
            textures
                .values()
                .filter(|entry| entry.role == Role::Sea)
                .filter_map(|entry| entry.liquid.as_ref())
                .find_map(|liquid| liquids.get(liquid).and_then(|l| l.preset.clone()))
        });
        let preset_tables = match &preset {
            Some(name) => presets
                .get(name)
                .cloned()
                .ok_or_else(|| format!("the preset {name} is not in the water map"))?,
            None => Preset::default(),
        };
        let sea: Sea =
            layered(preset_tables.sea, area_toml.sea).map_err(|e| format!("[sea]: {e}"))?;
        let shore: Shore =
            layered(preset_tables.shore, area_toml.shore).map_err(|e| format!("[shore]: {e}"))?;
        let wet: Wet = layered(map.wet, area_toml.wet).map_err(|e| format!("[wet]: {e}"))?;
        Ok(WaterFiles {
            textures,
            emitters,
            liquids,
            sea,
            shore,
            preset,
            wet,
            has_area_file,
            fall: map.fall,
            area_fall: area_toml.fall,
        })
    }

    /// The entry of texture `name`, by its name in any case.
    pub fn texture(&self, name: &str) -> Option<&TextureEntry> {
        self.textures.get(&name.to_ascii_lowercase())
    }

    /// The role of texture `name`, when the files give it one.
    pub fn role_of(&self, name: &str) -> Option<Role> {
        self.texture(name).map(|entry| entry.role)
    }

    /// The liquid of texture `name`, with its name, when the files give it
    /// one.
    pub fn liquid_of(&self, name: &str) -> Option<(&str, &Liquid)> {
        let liquid = self.texture(name)?.liquid.as_deref()?;
        self.liquids
            .get_key_value(liquid)
            .map(|(n, l)| (n.as_str(), l))
    }

    /// The entry of the emitter texture `name`, by its name in any case.
    pub fn emitter(&self, name: &str) -> Option<&EmitterEntry> {
        self.emitters.get(&name.to_ascii_lowercase())
    }

    /// Whether the files name any texture.
    pub fn names_textures(&self) -> bool {
        !self.textures.is_empty()
    }
}

/// A sea's, a shore's or the wet ground's numbers: the defaults, then the
/// preset's or the map's table, then the area's table on top.
fn layered<T: for<'de> Deserialize<'de>>(
    preset: Option<toml::Table>,
    area: Option<toml::Table>,
) -> Result<T, String> {
    let mut table = preset.unwrap_or_else(toml::Table::new);
    for (key, value) in area.unwrap_or_else(toml::Table::new) {
        table.insert(key, value);
    }
    toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string())
}
