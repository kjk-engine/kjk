//! An area's far view (`docs/DISTANCE.md`): the file `distance/<area>.toml`
//! in a mod folder. It describes the land beyond the area, the landmarks on
//! it, and the one haze over both. `game_distance` draws the land. Without
//! the file an area looks as before.

use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const FOLDER: &str = "distance";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Distance {
    #[serde(default)]
    pub edge: Edge,
    pub land: Option<Land>,
    #[serde(default, rename = "landmark")]
    pub landmarks: Vec<Landmark>,
    #[serde(default, rename = "built")]
    pub built: Vec<Built>,
    #[serde(default)]
    pub keep: Vec<Keep>,
    pub haze: Option<Haze>,
}

/// How the land joins the area's own ground.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Edge {
    /// The metres over which the ground's heights turn into the land's.
    pub blend_m: f32,
    /// How far the land runs on under the area's ground.
    pub overlap_m: f32,
    /// Textures that are the area's ground too, beside those that players walk
    /// on, such as the turf of hills and the water of a river.
    pub ground: Vec<String>,
}

impl Default for Edge {
    fn default() -> Edge {
        Edge {
            blend_m: 150.0,
            overlap_m: 20.0,
            ground: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Land {
    pub reach_m: f32,
    /// The height of the plain that the shapes stand on.
    pub base_m: f32,
    /// Stored levels, as every colour of the file.
    pub colour: [f32; 3],
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub shapes: Vec<Shape>,
    #[serde(default)]
    pub ripples: Ripples,
    #[serde(default)]
    pub layers: Layers,
    /// The most triangles that the land has, all the way round. They follow
    /// its outline on the screen, and its slopes and colours are in a picture.
    #[serde(default = "land_triangles")]
    pub triangles: usize,
    /// Parts of the land that no place in the area sees, which are not made.
    #[serde(default)]
    pub hidden: Vec<Hidden>,
    /// The area whose land this is, when that is another one next to it.
    pub shared: Option<Shared>,
    /// How much higher than `base_m` the plain lies, as pairs of the metres
    /// from the area's edge and that height, from near to far. Land that rises
    /// faster and faster shows its valleys to a player who stands low.
    #[serde(default)]
    pub rise: Vec<[f32; 2]>,
    #[serde(default, rename = "river")]
    pub rivers: Vec<River>,
    /// Single hills with a place of their own.
    #[serde(default, rename = "mound")]
    pub mounds: Vec<Mound>,
    #[serde(default, rename = "cliff")]
    pub cliffs: Vec<Cliff>,
    /// How deep rain has furrowed the slopes, as a multiple of what is usual. 0
    /// leaves them smooth.
    #[serde(default)]
    pub furrows: f32,
    /// What grows on the land. Without it the land is sand.
    pub cover: Option<Cover>,
    /// The land that an eye this high over the area sees is made too. Without
    /// it only what a player can see is made.
    #[serde(default)]
    pub seen_from_m: f32,
}

/// A river, with the valley that it has cut into the land.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct River {
    /// Places along its middle in the area's own metres: x, y, half its width
    /// and the height of its water. A smooth line goes through them.
    pub line: Vec<[f32; 4]>,
    /// How far from the water the hills stand back.
    pub valley_m: f32,
    /// How high the walls of earth are at most where a bend cuts into a hill.
    /// 0 makes none.
    #[serde(default)]
    pub bluff_m: f32,
    /// Where its bends show from.
    pub open: Option<Open>,
}

/// Land in front of a river's bends that is kept so low that they show.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    /// The eye that sees them, in the area's own metres.
    pub eye: [f32; 3],
    /// Bends farther from the eye than this may be hidden.
    pub to_m: f32,
}

/// One soft hill with folds on its flanks.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mound {
    /// Its middle in the area's own metres.
    pub at: [f32; 2],
    /// How high it stands over the plain there.
    pub height_m: f32,
    /// How long and how wide it is.
    pub size_m: [f32; 2],
    /// The way its length lies, in degrees counterclockwise from east.
    #[serde(default)]
    pub turn: f32,
    /// How deep its folds are, as a multiple of what is usual.
    #[serde(default = "whole")]
    pub folds: f32,
    /// How much riper (up to 1) or greener (down to -1) its grass is than the
    /// cover's `ripe` makes it.
    #[serde(default)]
    pub ripe: f32,
}

/// A long wall of folded earth with grass on its top, which faces the area.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cliff {
    /// The middle of its foot in the area's own metres.
    pub at: [f32; 2],
    pub height_m: f32,
    pub wide_m: f32,
    /// How far back its top goes before it has sunk to the land behind it.
    pub deep_m: f32,
    /// How far it is turned from facing the area, in degrees counterclockwise.
    #[serde(default)]
    pub turn: f32,
    pub colour: [f32; 3],
    /// How many old standing stones are on its top, and how high they are.
    #[serde(default)]
    pub stones: usize,
    #[serde(default = "stone_m")]
    pub stone_m: f32,
    /// How wide a waterfall is that drops from its top. 0 has none.
    #[serde(default)]
    pub fall_m: f32,
    /// Where the waterfall is, from -1 at the left end to 1 at the right end.
    #[serde(default)]
    pub fall_at: f32,
}

fn stone_m() -> f32 {
    20.0
}

/// Grass over the whole land. Its colours follow the shape of the ground.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cover {
    /// The grass in hollows and by the water, on slopes, and on crests (stored
    /// levels).
    pub low: [f32; 3],
    pub slope: [f32; 3],
    pub high: [f32; 3],
    /// The colour of the area's own ground at its end. The cover starts with it
    /// and turns into its own colours over `near_m`.
    pub near: [f32; 3],
    #[serde(default = "near_m")]
    pub near_m: f32,
    /// Bare earth, on the walls of a river's bends.
    pub earth: [f32; 3],
    /// How wide the drifts of one kind of grass are.
    #[serde(default = "drift_m")]
    pub drift_m: f32,
    /// How much brighter the grass is with the first sun behind it, and the
    /// colour of the light that comes through it.
    #[serde(default)]
    pub glow: f32,
    #[serde(default = "glow_colour")]
    pub glow_colour: [f32; 3],
    /// Whether blades of grass stand on the nearest crests.
    #[serde(default)]
    pub tufts: bool,
    /// How clearly the gusts of the wind show, from 0 to 1.
    #[serde(default)]
    pub waves: f32,
    /// Patches of shade that go over the land with the wind, as from broken
    /// clouds: how much of the first sun they take, from 0 to 1, and how wide
    /// they are. They begin some way beyond the area.
    #[serde(default)]
    pub dapple: f32,
    #[serde(default = "dapple_m")]
    pub dapple_m: f32,
    /// How fast the patches go, as a multiple of the wind.
    #[serde(default = "dapple_speed")]
    pub dapple_speed: f32,
    /// How much of the grass is ripe, from -1 to 1. 0 is an even mix.
    #[serde(default)]
    pub ripe: f32,
    /// The water's own colour, without what it mirrors.
    #[serde(default = "water")]
    pub water: [f32; 3],
}

fn near_m() -> f32 {
    200.0
}

fn drift_m() -> f32 {
    120.0
}

fn dapple_m() -> f32 {
    700.0
}

fn dapple_speed() -> f32 {
    2.2
}

fn glow_colour() -> [f32; 3] {
    [1.0, 0.8, 0.45]
}

fn water() -> [f32; 3] {
    [0.20, 0.22, 0.20]
}

/// A part of the land behind something that always covers it, such as a town.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hidden {
    /// In degrees counterclockwise from east, from the middle of this area's
    /// playable ground.
    pub arc: [f32; 2],
    /// How far out from there it goes.
    pub to_m: f32,
}

/// The land of a neighbouring area, seen from this one. The shapes and the
/// landmarks keep the neighbour's numbers, and so stand at the same places of
/// its land. The land's `base_m` and `ripples` are this area's.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    /// One place in the neighbour, and the same place in this area.
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// How far the neighbour is turned to lie beside this area, in degrees
    /// counterclockwise.
    pub turn: f32,
    /// The middle of the neighbour's playable ground, and how far the edge of
    /// its drawn ground stands from there on average.
    pub middle: [f32; 2],
    pub edge_m: f32,
}

/// The broad ripples and the wind's streaks on the land's sand. They are
/// drawn, and move no ground.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Ripples {
    /// From one ripple to the next, for the small and the large ones.
    pub length_m: [f32; 2],
    /// How steep their sides are, as rise over run. 0 draws none.
    pub steep: f32,
    /// The way the wind blows, which lies across them.
    pub wind: [f32; 2],
    /// How much lighter and darker the wind's streaks are, from 0 to 1.
    pub streaks: f32,
}

impl Default for Ripples {
    fn default() -> Ripples {
        Ripples {
            length_m: [7.0, 23.0],
            steep: 0.0,
            wind: [1.0, 0.0],
            streaks: 0.15,
        }
    }
}

/// The beds of the land's rock. Each lies at one height over the plain, on
/// every block of rock and every landmark with `layers`. Over the highest one
/// they begin again.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Layers {
    /// From the lowest bed up, at most `MOST_BEDS`.
    pub beds: Vec<Bed>,
}

pub const MOST_BEDS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bed {
    /// The height of its upper end over the plain.
    pub to_m: f32,
    pub colour: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    Dunes,
    /// A flat-topped wall of rock. `length_m` is how far its canyons lie apart.
    Ridges,
    /// Single blocks and towers of the same rock. `length_m` is their width.
    Buttes,
    /// Open level ground in its own colour, such as gravel or salt.
    Flats,
    /// Soft, rounded hills with folds between them. `length_m` is their width.
    Hills,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub kind: ShapeKind,
    /// Where it starts and ends, in metres from the area's edge.
    pub from_m: [f32; 2],
    pub height_m: [f32; 2],
    /// From one crest to the next.
    pub length_m: [f32; 2],
    #[serde(default)]
    pub wind: [f32; 2],
    /// The part of the land that has it, from 0 to 1. The rest lies open.
    #[serde(default = "whole")]
    pub cover: f32,
    /// The part of the way round that has it, in degrees counterclockwise
    /// from east, from the middle of the area. All of it without this.
    pub arc: Option<[f32; 2]>,
    /// Parts of the way round that it leaves free, in the same degrees.
    #[serde(default)]
    pub gaps: Vec<[f32; 2]>,
    /// The colour of its sand, rock or ground. The land's own without it.
    pub colour: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Landmark {
    pub name: String,
    /// A `.glb` in the file's folder, 1 m high, standing on 0.
    pub model: String,
    /// Degrees counterclockwise from east, from the middle of the area.
    pub bearing: f32,
    pub distance_m: f32,
    pub height_m: f32,
    #[serde(default)]
    pub turn: f32,
    pub colour: [f32; 3],
    /// The colours of the model's materials by name. The rest has `colour`.
    #[serde(default)]
    pub parts: std::collections::BTreeMap<String, [f32; 3]>,
    /// How much of the haze it takes, from 0 to 1, over what lies on the
    /// horizon.
    #[serde(default = "whole")]
    pub haze: f32,
    /// Whether it shows the layers of the land's rock.
    #[serde(default)]
    pub layers: bool,
    /// The height and the width of a flat hill of rock that it stands on.
    pub hill_m: Option<[f32; 2]>,
}

fn sky_from() -> [f32; 2] {
    [300.0, 2500.0]
}

fn whole() -> f32 {
    1.0
}

fn land_triangles() -> usize {
    23_000
}

fn yes() -> bool {
    true
}

/// Far buildings, or ground beyond the area's own, as a model in the area's
/// own metres and at its own place. Each of its meshes is drawn by itself, so
/// that those behind the camera cost nothing.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Built {
    pub name: String,
    /// A `.glb` in the file's folder, with texture coordinates for the two
    /// pictures.
    pub model: String,
    /// A `.png` in the file's folder: the colour (stored levels), and in the
    /// alpha how much of the sky each place sees.
    pub picture: String,
    /// A `.png` in the file's folder that says how the light falls: how much
    /// of the first sun (red) and of the second sun (green) reaches the
    /// place, with the angle of its surface and the shadows on it, and how
    /// far the surface faces up (blue, 0 is straight down).
    pub light: String,
    /// How much of the haze it takes. Over 1 it gets pale sooner than the
    /// land.
    #[serde(default = "whole")]
    pub haze: f32,
    /// Whether it is ground, which the land joins at its edge.
    #[serde(default)]
    pub ground: bool,
}

/// A room whose models beyond the edge stay, with land under them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keep {
    pub room: String,
    /// The height of the ground under its models.
    pub ground_m: f32,
}

/// One haze over the area and the land beyond it. It is the sum of a low
/// haze that is soon complete and a thin one that goes on.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Haze {
    /// How much the low haze covers at most.
    pub low_most: f32,
    /// The metres over which it reaches two thirds of that.
    pub low_m: f32,
    /// The same for the thin haze, which covers the rest.
    pub thin_m: f32,
    /// How much of the haze the land's rock takes, from 0 to 1, over what lies
    /// on the horizon.
    #[serde(default = "whole")]
    pub rock: f32,
    /// The metres from the eye over which the haze goes from the area's own
    /// colour to the sky's.
    #[serde(default = "sky_from")]
    pub sky_m: [f32; 2],
    /// Whether the area's own surfaces take this haze too. Without it they
    /// keep the area's fog.
    #[serde(default = "yes")]
    pub area: bool,
    /// The haze that lies on the horizon, in which the foot of a very far
    /// thing gets lost. Only the land has it.
    #[serde(default)]
    pub horizon: Horizon,
    #[serde(default)]
    pub drift: Drift,
    #[serde(default)]
    pub shimmer: Shimmer,
    #[serde(default)]
    pub mist: Mist,
    #[serde(default)]
    pub air: Air,
}

/// The air between the rows of hills. It has the colour of the sky behind them
/// in every direction, and grows with distance.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Air {
    /// How much it covers at most, from 0 to 1.
    pub most: f32,
    /// Where it begins, in metres from the eye.
    pub from_m: f32,
    /// The metres beyond that over which it reaches half of `most`.
    pub half_m: f32,
    /// How much brighter the sky over the horizon is with its clouds than the
    /// calculated sky alone (red, green and blue). The haze takes the colour
    /// of the calculated sky times this.
    pub clouds: [f32; 3],
}

impl Default for Air {
    fn default() -> Air {
        Air {
            most: 0.0,
            from_m: 0.0,
            half_m: 1500.0,
            clouds: [1.0; 3],
        }
    }
}

/// Thin mist over the rivers of the land.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Mist {
    /// How much it covers at most, from 0 to 1.
    pub most: f32,
    /// How far from the water a third of it is left.
    pub wide_m: f32,
    /// The metres from the eye over which it comes in.
    pub from_m: [f32; 2],
}

/// Veils of dust that drift with the wind over the plain and along the feet
/// of the rock, and thin and thicken as they go.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Drift {
    /// How uneven the veils make the haze, from 0 to 1. 0 turns them off.
    pub strength: f32,
    /// How fast they go, as a multiple of the wind.
    pub speed: f32,
}

impl Default for Drift {
    fn default() -> Drift {
        Drift {
            strength: 0.0,
            speed: 1.0,
        }
    }
}

/// Hot air over the plain, in which far things low on the horizon waver. Only
/// the land and its landmarks bend.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Shimmer {
    /// How far they move at most, in pixels of a screen 1080 pixels high. 0
    /// turns it off, and the mirage with it.
    pub strength: f32,
    pub speed: f32,
    /// How bright the strip under a far thing gets now and then, from 0 to 1.
    pub mirage: f32,
}

impl Default for Shimmer {
    fn default() -> Shimmer {
        Shimmer {
            strength: 0.0,
            speed: 1.0,
            mirage: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Horizon {
    /// How much it covers at most, from 0 to 1.
    pub most: f32,
    /// Where it begins, and where it is complete.
    pub from_m: [f32; 2],
    /// The height over the plain at which a third of it is left.
    pub high_m: f32,
}

impl Distance {
    pub fn parse(text: &str) -> Result<Distance, String> {
        let file: Distance = toml::from_str(text).map_err(|error| error.to_string())?;
        if let Some(land) = &file.land
            && !(500.0..=20_000.0).contains(&land.reach_m)
        {
            return Err("reach_m must be from 500 to 20000".into());
        }
        if (file.land.iter()).any(|land| land.triangles < 500) {
            return Err("triangles must be at least 500".into());
        }
        if let Some(haze) = &file.haze
            && !((0.0..1.0).contains(&haze.low_most) && haze.low_m > 1.0 && haze.thin_m > 1.0)
        {
            return Err("[haze] needs low_most from 0 to 1, and low_m and thin_m over 1".into());
        }
        if (file.land.iter()).any(|land| {
            let beds = &land.layers.beds;
            beds.len() > MOST_BEDS || !beds.is_sorted_by(|a, b| a.to_m < b.to_m)
        }) {
            return Err(format!(
                "[land.layers] has at most {MOST_BEDS} beds, from the lowest up"
            ));
        }
        if (file.land.iter().flat_map(|land| &land.shapes)).any(|s| s.length_m[0] < 5.0) {
            return Err("a shape's length_m must be at least 5".into());
        }
        if (file.land.iter()).any(|land| !land.rise.is_sorted_by(|a, b| a[0] < b[0])) {
            return Err("rise must go from near to far".into());
        }
        if (file.land.iter().flat_map(|land| &land.rivers))
            .any(|river| river.line.len() < 2 || river.valley_m < 1.0)
        {
            return Err("a river needs two places in its line, and valley_m of 1 or more".into());
        }
        Ok(file)
    }
}

/// The far view of `area` from the last of `mods` that has one, with the
/// folder of its file.
pub fn find<'a>(
    mods: impl DoubleEndedIterator<Item = &'a Path>,
    area: &str,
) -> Option<Result<(PathBuf, Distance), String>> {
    mods.rev().find_map(|root| {
        let folder = root.join(FOLDER);
        let file = folder.join(format!("{}.toml", area.to_ascii_lowercase()));
        let text = std::fs::read_to_string(&file).ok()?;
        Some(
            Distance::parse(&text)
                .map(|distance| (folder, distance))
                .map_err(|why| format!("{}: {why}", file.display())),
        )
    })
}
