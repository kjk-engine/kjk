//! An area's sky file, `sky/<area>.toml` in a mod of the profile. It owns
//! the area's suns and moons and the colour of its soft light (`docs/SKY.md`).
//!
//! A file may start from a preset of its own mod's `sky/presets.toml`
//! (`like`). The preset's tables are filled into the file's, and the file's
//! own keys win. A list such as `[[sun]]` is taken whole from one of them.
//!
//! The game reads the suns from `sky_now::SkyNow`, never from here. The bake
//! takes them from `Sky::bake_args`. An area without a sky file keeps the
//! suns of its bake, and its light file's `[bake.sun]`.

use bevy::math::Vec3;
use toml_edit::{DocumentMut, Item, Table};

pub mod clouds;
pub mod flash;
pub mod flight;
pub mod ship_model;
pub mod traffic;

/// The shader and the bake have room for two lights with shadows.
pub const MOST_LIGHTS: usize = 2;

/// A sun or a moon.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// The way toward it, in game space, as the file has it.
    pub toward: [f64; 3],
    /// The level a surface that faces it squarely shows of it, as a light
    /// file's `[bake.sun]` gives it: the linear light is its power 2.2.
    pub colour: [f64; 3],
    pub moon: bool,
    /// How wide its disc is seen, in degrees.
    pub size_deg: f64,
    /// How bright its disc is against its light on a surface.
    pub brightness: f64,
    /// The colour of the disc and of the glare around it. Without it they have
    /// the hue of the light.
    pub disc_colour: Option<[f64; 3]>,
    /// How bright the tight halo at the disc's edge is against the disc, and
    /// how far from the edge it falls to a third, in widths of the disc. So a
    /// larger disc has a larger halo.
    pub halo: f64,
    pub halo_widths: f64,
    /// How bright the wide glow around the disc is against the disc, and how
    /// far from the middle it falls to half, in widths of the disc.
    pub glow: f64,
    pub glow_widths: f64,
    /// The fan it shines through (`[sun.stencil]`).
    pub stencil: Option<Stencil>,
}

/// A moon or a planet that is only seen (`[[body]]`). It gives the area no
/// light, so an area may have any number, and the bake does not know them.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// The way toward it, in game space, as the file has it.
    pub toward: [f64; 3],
    /// How wide it is seen, in degrees.
    pub size_deg: f64,
    /// The level its lit side shows where the light meets it squarely.
    pub colour: [f64; 3],
    /// The way from it toward its light, in game space. Without it the first
    /// sun lights it.
    pub lit_from: Option<[f64; 3]>,
    /// The share of its light that its dark side shows too, from 0 to 1.
    pub dark_side: f64,
    /// The share of its face that dark plains cover, about.
    pub plains: f64,
    /// What the plains show, against `colour`.
    pub plains_colour: [f64; 3],
    /// How many craters it has, against the Earth's moon.
    pub craters: f64,
    /// How high its ground stands, against the Earth's moon.
    pub relief: f64,
    /// How far time has worn the craters down, from 0 to 1.
    pub wear: f64,
    /// How many long, fine cracks run through its ice. 0 is a moon of rock.
    pub cracks: f64,
    /// Another number gives another face.
    pub seed: f64,
}

impl Body {
    /// The way toward it in Bevy's space.
    pub fn way(&self) -> Vec3 {
        way(self.toward)
    }

    /// The way toward its light in Bevy's space, with the first sun at `sun`.
    /// Without any light it is seen full.
    pub fn light_way(&self, sun: Option<Vec3>) -> Vec3 {
        self.lit_from.map(way).or(sun).unwrap_or(-self.way())
    }

    /// The linear light of the plains, against `linear`.
    pub fn plains_linear(&self) -> Vec3 {
        vec3(self.plains_colour).powf(crate::stored_fill::GAMMA)
    }

    /// Its linear light where its own light meets it squarely.
    pub fn linear(&self) -> Vec3 {
        vec3(self.colour).powf(crate::stored_fill::GAMMA)
    }
}

/// A fan in a round opening, which a light shines through. The shader works
/// its shadow out from these numbers, in metres. Its middle and its turn are
/// those of the mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Stencil {
    /// The node of the room's mesh that turns.
    pub mesh: String,
    pub blades: f64,
    /// How far the blades reach from the middle.
    pub reach: f64,
    /// Half a blade's width at the hub, and at its widest.
    pub hub_half_width: f64,
    pub half_width: f64,
    pub hub: f64,
    /// How far from the middle the blades are at their widest.
    pub widest_from: f64,
    /// The radius of the opening. No light passes outside it.
    pub opening: f64,
}

impl Light {
    /// The way toward it in Bevy's space, worked out as the bake does.
    pub fn way(&self) -> Vec3 {
        way(self.toward)
    }

    /// The linear light of its disc: as bright as its light on a surface, times
    /// `brightness`, in the disc's own colour. `light` is its light now.
    pub fn disc(&self, light: Vec3) -> Vec3 {
        let luma = |colour: Vec3| colour.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        let hue = self.disc_colour.map_or(light, |colour| {
            let own = vec3(colour).powf(crate::stored_fill::GAMMA);
            own * (luma(light) / luma(own).max(1e-6))
        });
        hue * self.brightness as f32
    }

    /// The stored level of the light it gives the area, less while it sets
    /// (`sky_now::share_up`).
    fn given(&self) -> [f64; 3] {
        let share = crate::sky_now::share_up(self.way().y);
        self.colour.map(|part| part * f64::from(share).powf(1.0 / 2.2))
    }

    /// Its linear light on a surface that faces it.
    pub fn linear(&self) -> Vec3 {
        vec3(self.colour).powf(crate::stored_fill::GAMMA)
    }
}

/// The air of a calculated sky. 1 is the Earth's, where a key says how much.
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    /// The gas that makes a sky blue.
    pub gas: f64,
    /// What the gas's colour is times: 1, 1, 1 scatters as the Earth's.
    pub gas_colour: [f64; 3],
    pub gas_height_km: f64,
    pub dust: f64,
    /// The share of each colour that the dust scatters. It absorbs the rest.
    pub dust_colour: [f64; 3],
    pub dust_height_km: f64,
    /// How far the dust scatters light on ahead, from 0 (to every side) to
    /// just under 1. More makes a brighter, smaller haze around the suns.
    pub dust_forward: f64,
    /// The share of the light the dust scatters that its coarse grains send
    /// almost straight on, and how far on, as `dust_forward`. They make the
    /// fierce glare around a sun in a dusty sky.
    pub coarse_dust: f64,
    pub coarse_forward: f64,
    /// A second layer of dust high up, against the Earth's dust at the ground.
    /// 0 leaves it out. It is thickest at its height and ends its depth above
    /// and below that.
    pub high_dust: f64,
    pub high_dust_colour: [f64; 3],
    pub high_dust_height_km: f64,
    pub high_dust_depth_km: f64,
    pub high_dust_forward: f64,
    pub ozone: f64,
    /// How bright the sky is against the suns' light.
    pub brightness: f64,
    /// How far the suns that light the air are white, from 0 (their own
    /// colour) to 1. A sun whose light on the ground was chosen warm would
    /// otherwise turn the sky grey.
    pub white_suns: f64,
    pub planet_km: f64,
}

impl Default for Air {
    fn default() -> Air {
        Air {
            gas: 1.0,
            gas_colour: [1.0; 3],
            gas_height_km: 8.0,
            dust: 1.0,
            dust_colour: [0.9; 3],
            dust_height_km: 1.2,
            dust_forward: 0.8,
            coarse_dust: 0.0,
            coarse_forward: 0.93,
            high_dust: 0.0,
            high_dust_colour: [1.0; 3],
            high_dust_height_km: 10.0,
            high_dust_depth_km: 2.0,
            high_dust_forward: 0.7,
            ozone: 1.0,
            brightness: 1.0,
            white_suns: 0.0,
            planet_km: 6360.0,
        }
    }
}

/// A colour that a part of the calculated sky is pulled to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pull {
    /// The level that part of the sky shows at a strength of 1.
    pub colour: [f64; 3],
    /// From 0 (the calculated colour) to 1.
    pub strength: f64,
}

/// The stars of a calculated sky.
#[derive(Clone, Debug, PartialEq)]
pub struct Stars {
    /// The linear light of the brightest star. 0 draws none.
    pub brightness: f64,
    /// The share of the sky's places that hold a star, from 0 to 1.
    pub amount: f64,
    /// The linear light of the band of the galaxy at its brightest.
    pub band: f64,
    /// How far over the horizon the air hides them, in degrees.
    pub from_deg: f64,
}

impl Default for Stars {
    fn default() -> Stars {
        Stars {
            brightness: 0.0,
            amount: 0.2,
            band: 0.0,
            from_deg: 12.0,
        }
    }
}

/// The final picture as an eye used to the dark sees it (`night_eye`).
#[derive(Clone, Debug, PartialEq)]
pub struct NightEye {
    /// How far it goes in the dark, from 0 to 1.
    pub strength: f64,
    /// The hue of what the eye sees in the dark. Its brightness says nothing.
    pub colour: [f64; 3],
}

impl Default for NightEye {
    fn default() -> NightEye {
        NightEye {
            strength: 0.75,
            colour: [0.60, 0.74, 1.0],
        }
    }
}

/// A sky file.
#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    /// The suns, then the moons.
    pub lights: Vec<Light>,
    /// The moons and planets that are only seen. A later one stands in front
    /// of an earlier one.
    pub bodies: Vec<Body>,
    /// The level a surface that sees the whole sky shows of it.
    pub soft_light: Option<[f64; 3]>,
    /// The colour of the area's fog under this sky. Without it the fog keeps
    /// the area's own.
    pub fog_colour: Option<[f64; 3]>,
    /// Half the width of each light as the bake sees it, in radians.
    pub shadow_width: Option<f64>,
    /// Whether the sky is calculated (`draw = "calculated"`) and drawn in
    /// place of the rooms `replaces`. Without it the game's own sky stays.
    pub calculated: bool,
    /// The sky rooms that a calculated sky takes the place of.
    pub replaces: Vec<String>,
    /// The textures of the rooms' meshes that KOTOR lets glow and that take
    /// the area's light instead, such as a town painted on a card by day.
    pub no_glow: Vec<String>,
    pub air: Air,
    /// The colour of the flat ground that reaches from the area to the
    /// horizon.
    pub ground: [f64; 3],
    /// How far below the horizon the dust still hides that ground, in
    /// degrees.
    pub ground_veil_deg: f64,
    /// The sky straight up, and how fast its pull fades toward the horizon.
    pub top: Pull,
    pub top_reach: f64,
    /// The sky high up, pulled after `top` and `horizon`: its pull starts at a
    /// height over the horizon and is whole at another, in degrees. The light
    /// scattered around the suns stays.
    pub zenith: Pull,
    pub zenith_from_deg: f64,
    pub zenith_full_deg: f64,
    /// The sky just over the horizon, and how high its pull reaches.
    pub horizon: Pull,
    pub horizon_height_deg: f64,
    pub stars: Stars,
    pub night_eye: NightEye,
    /// The clouds of a calculated sky.
    pub clouds: Option<clouds::Clouds>,
    /// The ships that fly over the area.
    pub traffic: traffic::Traffic,
}

impl Default for Sky {
    fn default() -> Sky {
        Sky {
            lights: Vec::new(),
            bodies: Vec::new(),
            soft_light: None,
            fog_colour: None,
            shadow_width: None,
            calculated: false,
            replaces: Vec::new(),
            no_glow: Vec::new(),
            air: Air::default(),
            ground: [0.5; 3],
            ground_veil_deg: 0.0,
            top: Pull::default(),
            top_reach: 0.5,
            zenith: Pull::default(),
            zenith_from_deg: 15.0,
            zenith_full_deg: 60.0,
            horizon: Pull::default(),
            horizon_height_deg: 6.0,
            stars: Stars::default(),
            night_eye: NightEye::default(),
            clouds: None,
            traffic: traffic::Traffic::default(),
        }
    }
}

/// A way of the file in Bevy's space.
fn way(toward: [f64; 3]) -> Vec3 {
    let toward = vec3(toward).normalize();
    Vec3::new(toward.x, toward.z, -toward.y).normalize_or_zero()
}

fn vec3(numbers: [f64; 3]) -> Vec3 {
    Vec3::from_array(numbers.map(|number| number as f32))
}

impl Sky {
    /// Reads the sky file `text`, with the text of its mod's presets.
    pub fn parse(text: &str, presets: Option<&str>) -> Result<Sky, String> {
        Sky::of(document(text, presets)?.as_table())
    }

    /// The sky of a file whose preset is filled in (`document`).
    pub fn of(table: &Table) -> Result<Sky, String> {
        let top_keys = [
            "sun",
            "moon",
            "body",
            "soft_light",
            "fog_colour",
            "shadow_width",
            "draw",
            "replaces",
            "no_glow",
            "air",
            "ground",
            "top",
            "zenith",
            "horizon",
            "stars",
            "night_eye",
            "clouds",
            "ship",
            "lane",
        ];
        known(table, "", &top_keys)?;
        let mut lights = Vec::new();
        for (key, moon) in [("sun", false), ("moon", true)] {
            for entry in tables(table, key)? {
                lights.push(light(entry, key, moon)?);
            }
        }
        if lights.len() > MOST_LIGHTS {
            return Err(format!(
                "it has {} suns and moons, and the game draws the light of {MOST_LIGHTS} at most. A moon that is only seen is a [[body]]",
                lights.len()
            ));
        }
        let bodies = (tables(table, "body")?.into_iter())
            .zip(1..)
            .map(|(table, number)| body(table, number))
            .collect::<Result<_, _>>()?;
        let shadow_width = match table.get("shadow_width") {
            None => None,
            Some(item) => Some(
                number(item)
                    .filter(|width| (0.0..=0.5).contains(width))
                    .ok_or("`shadow_width` is not a number from 0 to 0.5")?,
            ),
        };
        let soft_light = match table.get("soft_light") {
            None => None,
            Some(item) => {
                Some(colour(item).ok_or("`soft_light` is not three numbers of 0 or more")?)
            }
        };
        let fog_colour = match table.get("fog_colour") {
            None => None,
            Some(item) => {
                Some(colour(item).ok_or("`fog_colour` is not three numbers of 0 or more")?)
            }
        };
        let calculated = match table.get("draw").map(|item| item.as_str()) {
            None | Some(Some("original")) => false,
            Some(Some("calculated")) => true,
            Some(_) => return Err("`draw` is not \"original\" or \"calculated\"".into()),
        };
        let mut sky = Sky {
            lights,
            bodies,
            soft_light,
            fog_colour,
            shadow_width,
            calculated,
            replaces: names(table, "replaces")?,
            no_glow: names(table, "no_glow")?,
            clouds: clouds::Clouds::of(table)?,
            traffic: traffic::Traffic::of(table)?,
            ..Default::default()
        };
        if let Some(air) = Keys::of(table, "air")? {
            let own = &mut sky.air;
            air.number("gas", &mut own.gas, 0.0..=50.0)?;
            air.colour("gas_colour", &mut own.gas_colour)?;
            air.number("gas_height_km", &mut own.gas_height_km, 0.1..=50.0)?;
            air.number("dust", &mut own.dust, 0.0..=200.0)?;
            air.share("dust_colour", &mut own.dust_colour)?;
            air.number("dust_height_km", &mut own.dust_height_km, 0.05..=30.0)?;
            air.number("dust_forward", &mut own.dust_forward, 0.0..=0.98)?;
            air.number("coarse_dust", &mut own.coarse_dust, 0.0..=1.0)?;
            air.number("coarse_forward", &mut own.coarse_forward, 0.0..=0.98)?;
            air.number("high_dust", &mut own.high_dust, 0.0..=200.0)?;
            air.share("high_dust_colour", &mut own.high_dust_colour)?;
            air.number("high_dust_height_km", &mut own.high_dust_height_km, 0.0..=60.0)?;
            air.number("high_dust_depth_km", &mut own.high_dust_depth_km, 0.1..=30.0)?;
            air.number("high_dust_forward", &mut own.high_dust_forward, 0.0..=0.98)?;
            air.number("ozone", &mut own.ozone, 0.0..=20.0)?;
            air.number("brightness", &mut own.brightness, 0.0..=20.0)?;
            air.number("white_suns", &mut own.white_suns, 0.0..=1.0)?;
            air.number("planet_km", &mut own.planet_km, 500.0..=70_000.0)?;
            air.done()?;
        }
        if let Some(ground) = Keys::of(table, "ground")? {
            ground.colour("colour", &mut sky.ground)?;
            ground.number("veil_deg", &mut sky.ground_veil_deg, 0.0..=90.0)?;
            ground.done()?;
        }
        if let Some(top) = Keys::of(table, "top")? {
            top.colour("colour", &mut sky.top.colour)?;
            top.number("strength", &mut sky.top.strength, 0.0..=1.0)?;
            top.number("reach", &mut sky.top_reach, 0.05..=8.0)?;
            top.done()?;
        }
        if let Some(zenith) = Keys::of(table, "zenith")? {
            zenith.colour("colour", &mut sky.zenith.colour)?;
            zenith.number("strength", &mut sky.zenith.strength, 0.0..=1.0)?;
            zenith.number("from_deg", &mut sky.zenith_from_deg, 0.0..=89.0)?;
            zenith.number("full_deg", &mut sky.zenith_full_deg, 1.0..=90.0)?;
            zenith.done()?;
            if sky.zenith_full_deg <= sky.zenith_from_deg {
                return Err("[zenith] `full_deg` is not over `from_deg`".into());
            }
        }
        if let Some(horizon) = Keys::of(table, "horizon")? {
            horizon.colour("colour", &mut sky.horizon.colour)?;
            horizon.number("strength", &mut sky.horizon.strength, 0.0..=1.0)?;
            horizon.number("height_deg", &mut sky.horizon_height_deg, 0.1..=90.0)?;
            horizon.done()?;
        }
        if let Some(stars) = Keys::of(table, "stars")? {
            let own = &mut sky.stars;
            stars.number("brightness", &mut own.brightness, 0.0..=20.0)?;
            stars.number("amount", &mut own.amount, 0.0..=1.0)?;
            stars.number("band", &mut own.band, 0.0..=5.0)?;
            stars.number("from_deg", &mut own.from_deg, 0.1..=90.0)?;
            stars.done()?;
        }
        if let Some(eye) = Keys::of(table, "night_eye")? {
            eye.number("strength", &mut sky.night_eye.strength, 0.0..=1.0)?;
            eye.colour("colour", &mut sky.night_eye.colour)?;
            eye.done()?;
        }
        Ok(sky)
    }

    /// The stencil of the first sun, the only one the shader draws.
    pub fn stencil(&self) -> Option<&Stencil> {
        self.lights.first()?.stencil.as_ref()
    }

    /// The numbers `kjk detail-bake --sun` takes: the first light's way and
    /// colour, the soft light, the second light, and the width. None for a
    /// sky that gives no light at all.
    pub fn bake_args(&self) -> Option<String> {
        if self.lights.is_empty() && self.soft_light.is_none() {
            return None;
        }
        let dark = Light {
            toward: [0.0, 0.0, 1.0],
            colour: [0.0; 3],
            moon: false,
            size_deg: 0.0,
            brightness: 0.0,
            disc_colour: None,
            halo: 0.0,
            halo_widths: 1.0,
            glow: 0.0,
            glow_widths: 1.0,
            stencil: None,
        };
        let first = self.lights.first().unwrap_or(&dark);
        let mut numbers = Vec::new();
        numbers.extend(first.toward);
        numbers.extend(first.given());
        numbers.extend(self.soft_light.unwrap_or([0.0; 3]));
        if let Some(second) = self.lights.get(1) {
            numbers.extend(second.toward);
            numbers.extend(second.given());
        }
        numbers.extend(self.shadow_width);
        let words: Vec<String> = numbers.iter().map(f64::to_string).collect();
        Some(words.join(" "))
    }

    /// The same numbers as the `[bake.sun]` table of a light file.
    pub fn bake_table(&self) -> Option<String> {
        let words = self.bake_args()?;
        let words: Vec<&str> = words.split(' ').collect();
        let list = |range: std::ops::Range<usize>| format!("[{}]", words[range].join(", "));
        let mut text = format!(
            "toward = {}\ncolour = {}\nsky = {}\n",
            list(0..3),
            list(3..6),
            list(6..9)
        );
        let two = self.lights.len() > 1;
        if two {
            text.push_str(&format!(
                "toward2 = {}\ncolour2 = {}\n",
                list(9..12),
                list(12..15)
            ));
        }
        if self.shadow_width.is_some() {
            text.push_str(&format!("width = {}\n", words[words.len() - 1]));
        }
        Some(text)
    }
}

/// Whether the light file `text` still names suns (`[bake.sun]`), which a
/// sky file of the same area overrules.
pub fn light_file_names_suns(text: &str) -> bool {
    text.parse::<DocumentMut>().is_ok_and(|document| {
        document
            .get("bake")
            .and_then(|bake| bake.get("sun"))
            .is_some_and(|sun| {
                ["toward", "colour", "sky"]
                    .iter()
                    .any(|key| sun.get(key).is_some())
            })
    })
}

/// The sky file `text` with what it takes from its preset filled in, and
/// without its `like`.
pub fn document(text: &str, presets: Option<&str>) -> Result<DocumentMut, String> {
    let read = |text: &str| {
        text.parse::<DocumentMut>()
            .map_err(|error| error.to_string().trim_end().to_string())
    };
    let mut document = read(text)?;
    if let Some(like) = document.remove("like") {
        let name = like.as_str().ok_or("`like` is not a preset's name")?;
        let presets = presets.ok_or_else(|| {
            format!("`like` names the preset {name}, but the mod has no sky/presets.toml")
        })?;
        let presets = read(presets).map_err(|why| format!("sky/presets.toml: {why}"))?;
        let preset = presets
            .get(name)
            .and_then(Item::as_table)
            .ok_or_else(|| format!("sky/presets.toml has no preset {name}"))?;
        fill(document.as_table_mut(), preset);
    }
    Ok(document)
}

/// Gives `table` what it lacks of `preset`, table by table.
fn fill(table: &mut Table, preset: &Table) {
    for (key, item) in preset {
        match (table.get_mut(key), item) {
            (None, _) => {
                table.insert(key, item.clone());
            }
            (Some(Item::Table(own)), Item::Table(below)) => fill(own, below),
            _ => {}
        }
    }
}

/// Refuses a key that no part of the game reads, so a mistyped key is said.
fn known(table: &Table, place: &str, keys: &[&str]) -> Result<(), String> {
    match table.iter().find(|(key, _)| !keys.contains(key)) {
        None => Ok(()),
        Some((key, _)) => Err(format!("{place}`{key}` is not a key of a sky file")),
    }
}

fn tables<'a>(table: &'a Table, key: &str) -> Result<Vec<&'a Table>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(Item::ArrayOfTables(list)) => Ok(list.iter().collect()),
        Some(_) => Err(format!("`{key}` is not written as [[{key}]]")),
    }
}

fn names(table: &Table, key: &str) -> Result<Vec<String>, String> {
    let Some(item) = table.get(key) else {
        return Ok(Vec::new());
    };
    let wrong = || format!("`{key}` is not a list of names");
    item.as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|name| name.as_str().map(str::to_string).ok_or_else(wrong))
        .collect()
}

/// A table of the file, whose keys are read one by one into what they set.
/// `done` then refuses a key that nothing asked for.
struct Keys<'a> {
    table: &'a Table,
    place: String,
    asked: std::cell::RefCell<Vec<String>>,
}

impl<'a> Keys<'a> {
    fn of(table: &'a Table, name: &str) -> Result<Option<Keys<'a>>, String> {
        match table.get(name) {
            None => Ok(None),
            Some(Item::Table(own)) => Ok(Some(Keys::over(own, format!("[{name}]")))),
            Some(_) => Err(format!("`{name}` is not written as [{name}]")),
        }
    }

    fn over(table: &'a Table, place: String) -> Keys<'a> {
        Keys {
            table,
            place,
            asked: Default::default(),
        }
    }

    fn get(&self, key: &str) -> Option<&'a Item> {
        self.asked.borrow_mut().push(key.to_string());
        self.table.get(key)
    }

    fn number(
        &self,
        key: &str,
        into: &mut f64,
        range: std::ops::RangeInclusive<f64>,
    ) -> Result<(), String> {
        if let Some(item) = self.get(key) {
            *into = number(item)
                .filter(|value| range.contains(value))
                .ok_or_else(|| {
                    format!(
                        "{} `{key}` is not a number from {} to {}",
                        self.place,
                        range.start(),
                        range.end()
                    )
                })?;
        }
        Ok(())
    }

    fn colour(&self, key: &str, into: &mut [f64; 3]) -> Result<(), String> {
        if let Some(item) = self.get(key) {
            *into = colour(item).ok_or_else(|| {
                format!("{} `{key}` is not three numbers of 0 or more", self.place)
            })?;
        }
        Ok(())
    }

    /// A colour whose parts are shares, from 0 to 1.
    fn share(&self, key: &str, into: &mut [f64; 3]) -> Result<(), String> {
        self.colour(key, into)?;
        if into.iter().any(|part| *part > 1.0) {
            return Err(format!("{} `{key}` has a part over 1", self.place));
        }
        Ok(())
    }

    fn done(&self) -> Result<(), String> {
        let asked = self.asked.borrow();
        let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
        known(self.table, &format!("{} ", self.place), &asked)
    }
}

fn body(table: &Table, number: u32) -> Result<Body, String> {
    let keys = Keys::over(table, "[[body]]".into());
    let direction =
        |item: &Item| numbers(item).filter(|direction| vec3(*direction).length_squared() > 1e-6);
    let toward = (keys.get("toward").and_then(direction))
        .ok_or("a [[body]] has no `toward` with three numbers")?;
    let lit_from = match keys.get("lit_from") {
        None => None,
        Some(item) => {
            Some(direction(item).ok_or("[[body]] `lit_from` is not a direction of three numbers")?)
        }
    };
    let mut body = Body {
        toward,
        size_deg: 0.53,
        colour: [0.7; 3],
        lit_from,
        dark_side: 0.0,
        plains: 0.35,
        plains_colour: [0.73, 0.74, 0.78],
        craters: 1.0,
        relief: 1.0,
        wear: 0.0,
        cracks: 0.0,
        seed: f64::from(number),
    };
    keys.number("size_deg", &mut body.size_deg, 0.01..=90.0)?;
    keys.colour("colour", &mut body.colour)?;
    keys.number("dark_side", &mut body.dark_side, 0.0..=1.0)?;
    keys.number("plains", &mut body.plains, 0.0..=1.0)?;
    keys.colour("plains_colour", &mut body.plains_colour)?;
    keys.number("craters", &mut body.craters, 0.0..=4.0)?;
    keys.number("relief", &mut body.relief, 0.0..=4.0)?;
    keys.number("wear", &mut body.wear, 0.0..=1.0)?;
    keys.number("cracks", &mut body.cracks, 0.0..=4.0)?;
    keys.number("seed", &mut body.seed, 0.0..=1e6)?;
    keys.done()?;
    Ok(body)
}

fn light(table: &Table, key: &str, moon: bool) -> Result<Light, String> {
    let keys = Keys::over(table, format!("[[{key}]]"));
    let toward = keys
        .get("toward")
        .and_then(numbers)
        .filter(|toward| vec3(*toward).length_squared() > 1e-6)
        .ok_or_else(|| format!("a [[{key}]] has no `toward` with three numbers"))?;
    let colour = keys
        .get("colour")
        .and_then(colour)
        .ok_or_else(|| format!("a [[{key}]] has no `colour` with three numbers of 0 or more"))?;
    let mut light = Light {
        toward,
        colour,
        moon,
        size_deg: 0.53,
        brightness: 40.0,
        disc_colour: None,
        halo: 0.0,
        halo_widths: 0.5,
        glow: 0.02,
        glow_widths: 2.0,
        stencil: None,
    };
    keys.number("size_deg", &mut light.size_deg, 0.0..=60.0)?;
    keys.number("brightness", &mut light.brightness, 0.0..=1000.0)?;
    if keys.get("disc_colour").is_some() {
        let mut own = [0.0; 3];
        keys.colour("disc_colour", &mut own)?;
        light.disc_colour = Some(own);
    }
    keys.number("halo", &mut light.halo, 0.0..=1.0)?;
    keys.number("halo_widths", &mut light.halo_widths, 0.01..=20.0)?;
    keys.number("glow", &mut light.glow, 0.0..=1.0)?;
    keys.number("glow_widths", &mut light.glow_widths, 0.01..=40.0)?;
    if keys.get("stencil").is_some() {
        light.stencil = Keys::of(table, "stencil")?.map(stencil).transpose()?;
    }
    keys.done()?;
    Ok(light)
}

fn stencil(keys: Keys) -> Result<Stencil, String> {
    let mesh = (keys.get("mesh").and_then(Item::as_str))
        .ok_or("a [sun.stencil] has no `mesh`, the node of the fan")?;
    let metres = |key: &str| {
        (keys.get(key).and_then(number))
            .filter(|value| (0.01..=100.0).contains(value))
            .ok_or_else(|| format!("a [sun.stencil] has no `{key}` from 0.01 to 100"))
    };
    let stencil = Stencil {
        mesh: mesh.to_string(),
        blades: metres("blades")?.round().max(1.0),
        reach: metres("reach")?,
        hub_half_width: metres("hub_half_width")?,
        half_width: metres("half_width")?,
        hub: metres("hub")?,
        widest_from: metres("widest_from")?,
        opening: metres("opening")?,
    };
    keys.done()?;
    if stencil.widest_from <= stencil.hub {
        return Err("[sun.stencil] `widest_from` is not over `hub`".into());
    }
    Ok(stencil)
}

fn number(item: &Item) -> Option<f64> {
    item.as_float()
        .or_else(|| item.as_integer().map(|value| value as f64))
        .filter(|value| value.is_finite())
}

fn numbers(item: &Item) -> Option<[f64; 3]> {
    let list = item.as_array()?;
    let found: Vec<f64> = list
        .iter()
        .filter_map(|value| {
            value
                .as_float()
                .or_else(|| value.as_integer().map(|value| value as f64))
                .filter(|value| value.is_finite())
        })
        .collect();
    (list.len() == 3).then(|| found.try_into().ok())?
}

fn colour(item: &Item) -> Option<[f64; 3]> {
    numbers(item).filter(|colour| colour.iter().all(|part| *part >= 0.0))
}
