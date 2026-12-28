//! The clouds of a sky file, `[clouds]` (`docs/SKY.md`). The thick ones have a
//! shape from their `kind`, and the thin ones are one flat layer above them,
//! `[clouds.thin]`. The numbers of a kind are only where a file starts from:
//! every one of them has a key.
//!
//! `game_sky` draws them. Where they stand follows from the file and a number
//! of seconds alone, so two players see the same sky (`Drift`).

use bevy::math::{DVec2, Vec2, Vec3};
use toml_edit::{Item, Table};

use super::{Keys, number, tables, vec3};

/// The most clouds that a file places by hand. The shader's list is as long.
pub const MOST_BANKS: usize = 24;

/// The form of the thick clouds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Long, shallow banks, each placed by hand (`Bank`).
    Banks,
    /// Separate heaps with flat bases.
    Heaps,
    /// One closed cover with thinner and thicker places.
    Blanket,
    /// A heavy, uneven cover with one opening.
    Storm,
}

/// A thick cloud placed by hand, seen from the middle of the area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bank {
    /// Degrees counterclockwise from east.
    pub bearing_deg: f64,
    pub wide_deg: f64,
    pub distance_m: f64,
    /// How far it reaches from its near side to its far one.
    pub deep_m: f64,
    pub height_m: f64,
    /// Against the density of all the clouds.
    pub density: f64,
}

/// The flat, high layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thin {
    /// How thick it is. 0 draws none.
    pub amount: f64,
    pub height_m: f64,
    /// The way its streaks run, in degrees counterclockwise from east.
    pub streak_deg: f64,
    /// How large its pattern is.
    pub size_m: f64,
    /// How much of it stands on the first sun's side of the sky alone.
    pub sun_side: f64,
    /// How far it closes its gaps.
    pub fill: f64,
    /// From fine threads (0) to broad veils (1).
    pub broad: f64,
}

/// `[clouds]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Clouds {
    pub kind: Kind,
    pub seed: u32,
    /// The share of the sky that the clouds take, about. Banks have none, as
    /// each is placed by hand.
    pub cover: f64,
    /// How high they hang, and how tall the tallest stand over that.
    pub base_m: f64,
    pub height_m: f64,
    /// What a kilometre of cloud takes out of the light, against its kind's.
    pub density: f64,
    /// How dark the creases are. 0 is the calculated light.
    pub detail: f64,
    /// How much brighter the bases are than the calculated light.
    pub base_light: f64,
    /// Metres a second toward east and north, up where the clouds are.
    pub wind: [f64; 2],
    /// How fast their bumps change, in metres a second.
    pub change: f64,
    /// How soft their edges are, in metres.
    pub edge_m: f64,
    /// How far the bumps reach out of the tops and out of the bases, how
    /// large they are, and how large the small bumps on them are.
    pub bumps_m: f64,
    pub base_bumps_m: f64,
    pub bump_size_m: f64,
    pub fine_size_m: f64,
    /// How much longer the bumps are along the wind than across it.
    pub stretch: f64,
    /// How far away the air hides most of a cloud.
    pub haze_m: f64,
    /// How far away the same clouds come again.
    pub repeat_m: f64,
    /// The suns' light on the clouds against their light on the land.
    pub brightness: f64,
    /// The light of the sky and the land on the clouds, against what it is.
    pub soft_light: f64,
    /// The hue of the first sun's light on the clouds. Without it, the sun's.
    pub sun_colour: Option<[f64; 3]>,
    /// How much of the suns' light the clouds' shade takes from the land,
    /// from 0 (none) to 1.
    pub shade: f64,
    pub banks: Vec<Bank>,
    pub thin: Option<Thin>,
}

impl Kind {
    fn named(name: &str) -> Option<Kind> {
        Some(match name {
            "banks" => Kind::Banks,
            "heaps" => Kind::Heaps,
            "blanket" => Kind::Blanket,
            "storm" => Kind::Storm,
            _ => return None,
        })
    }

    /// What a kilometre of its cloud takes out of the light at a density of 1.
    fn thickness(self) -> f64 {
        match self {
            Kind::Banks => 11.0,
            Kind::Heaps => 42.0,
            Kind::Blanket => 17.0,
            Kind::Storm => 16.0,
        }
    }

    /// The clouds that a file of this kind starts from.
    fn clouds(self) -> Clouds {
        let all = Clouds {
            kind: self,
            seed: 1,
            cover: 0.0,
            base_m: 1350.0,
            height_m: 620.0,
            density: 1.0,
            detail: 1.15,
            base_light: 0.3,
            wind: [10.0, 4.0],
            change: 1.0,
            edge_m: 260.0,
            bumps_m: 260.0,
            base_bumps_m: 130.0,
            bump_size_m: 4400.0,
            fine_size_m: 1100.0,
            stretch: 2.2,
            haze_m: 36_000.0,
            repeat_m: 110_000.0,
            brightness: 1.0,
            soft_light: 1.0,
            sun_colour: None,
            shade: 1.0,
            banks: Vec::new(),
            thin: None,
        };
        match self {
            Kind::Banks => all,
            Kind::Heaps => Clouds {
                cover: 0.4,
                base_m: 1250.0,
                height_m: 2300.0,
                wind: [12.0, 5.0],
                change: 1.4,
                edge_m: 55.0,
                bumps_m: 460.0,
                base_bumps_m: 50.0,
                bump_size_m: 4600.0,
                fine_size_m: 1150.0,
                stretch: 1.0,
                haze_m: 46_000.0,
                repeat_m: 72_000.0,
                ..all
            },
            Kind::Blanket => Clouds {
                cover: 1.0,
                base_m: 950.0,
                height_m: 1250.0,
                wind: [14.0, 4.0],
                change: 1.2,
                edge_m: 200.0,
                bumps_m: 240.0,
                base_bumps_m: 150.0,
                bump_size_m: 5200.0,
                fine_size_m: 1500.0,
                stretch: 1.7,
                haze_m: 19_000.0,
                repeat_m: 72_000.0,
                ..all
            },
            Kind::Storm => Clouds {
                cover: 0.9,
                base_m: 1000.0,
                height_m: 4600.0,
                wind: [20.0, 8.0],
                change: 2.5,
                edge_m: 160.0,
                bumps_m: 420.0,
                base_bumps_m: 300.0,
                bump_size_m: 5400.0,
                fine_size_m: 1350.0,
                stretch: 1.5,
                haze_m: 16_000.0,
                repeat_m: 96_000.0,
                ..all
            },
        }
    }
}

/// How far the wind has carried and changed the clouds after some seconds.
/// Every part is worked out as a remainder in 64 bits, so the clouds stay as
/// fine after a hundred hours as at the start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drift {
    /// How far the map of the clouds has moved, in kilometres, within its
    /// repeat.
    pub map_km: Vec2,
    /// How far the bumps have moved along the wind and upward, in their own
    /// sizes, from 0 to 1. The fine ones after them.
    pub bumps: Vec2,
    pub fine: Vec2,
    /// How far the flat layer has moved along its streaks and across them, in
    /// repeats of its pattern (`Thin::repeat_m`).
    pub thin: Vec2,
}

impl Thin {
    /// How far away the layer's pattern comes again.
    pub fn repeat_m(&self) -> f64 {
        self.size_m * 4.0
    }
}

/// How much faster the flat layer moves than the thick clouds below it.
const THIN_FASTER: f64 = 1.35;

impl Clouds {
    /// What a kilometre of cloud takes out of the light.
    pub fn thickness(&self) -> f64 {
        self.kind.thickness() * self.density
    }

    /// Where the wind has the clouds after `seconds`.
    pub fn drift(&self, seconds: f64) -> Drift {
        let wind = DVec2::from_array(self.wind);
        let way = wind * seconds;
        let bumps = |size: f64| {
            Vec2::new(
                (wind.length() * seconds / self.stretch / size).rem_euclid(1.0) as f32,
                (self.change * seconds / size).rem_euclid(1.0) as f32,
            )
        };
        let map = |part: f64| (part.rem_euclid(self.repeat_m) / 1000.0) as f32;
        Drift {
            map_km: Vec2::new(map(way.x), map(way.y)),
            bumps: bumps(self.bump_size_m),
            fine: bumps(self.fine_size_m),
            thin: self.thin.map_or(Vec2::ZERO, |thin| {
                let along = DVec2::from_angle(thin.streak_deg.to_radians());
                let gone = way * THIN_FASTER / thin.repeat_m();
                Vec2::new(
                    gone.dot(along).rem_euclid(1.0) as f32,
                    gone.dot(along.perp()).rem_euclid(1.0) as f32,
                )
            }),
        }
    }

    /// The light of a sun on the clouds, from its light `colour` on the land.
    /// `first` says that it is the first sun, whose hue the file may change.
    pub fn sunlight(&self, colour: Vec3, first: bool) -> Vec3 {
        let luma = |colour: Vec3| colour.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        let hue = self.sun_colour.filter(|_| first).map_or(colour, |own| {
            let own = vec3(own).powf(crate::stored_fill::GAMMA);
            own * (luma(colour) / luma(own).max(1e-6))
        });
        hue * self.brightness as f32
    }

    /// Reads `[clouds]` of the sky file `table`.
    pub(super) fn of(table: &Table) -> Result<Option<Clouds>, String> {
        let Some(keys) = Keys::of(table, "clouds")? else {
            return Ok(None);
        };
        let kind = (keys
            .get("kind")
            .and_then(Item::as_str)
            .and_then(Kind::named))
        .ok_or("[clouds] `kind` is not \"banks\", \"heaps\", \"blanket\" or \"storm\"")?;
        let mut own = kind.clouds();
        let mut seed = f64::from(own.seed);
        keys.number("seed", &mut seed, 0.0..=1e6)?;
        own.seed = seed as u32;
        if keys.get("cover").is_some() && kind == Kind::Banks {
            return Err(
                "[clouds] `cover` says nothing about banks. Each is a [[clouds.bank]]".into(),
            );
        }
        keys.number("cover", &mut own.cover, 0.0..=1.0)?;
        keys.number("base_m", &mut own.base_m, 200.0..=20_000.0)?;
        keys.number("height_m", &mut own.height_m, 50.0..=15_000.0)?;
        keys.number("density", &mut own.density, 0.0..=20.0)?;
        keys.number("detail", &mut own.detail, 0.0..=3.0)?;
        keys.number("base_light", &mut own.base_light, 0.0..=2.0)?;
        if let Some(item) = keys.get("wind") {
            own.wind = pair(item)
                .filter(|wind| wind.iter().all(|part| part.abs() <= 300.0))
                .ok_or("[clouds] `wind` is not two numbers from -300 to 300")?;
        }
        keys.number("change", &mut own.change, 0.0..=100.0)?;
        keys.number("edge_m", &mut own.edge_m, 5.0..=3000.0)?;
        keys.number("bumps_m", &mut own.bumps_m, 0.0..=5000.0)?;
        keys.number("base_bumps_m", &mut own.base_bumps_m, 0.0..=5000.0)?;
        keys.number("bump_size_m", &mut own.bump_size_m, 200.0..=50_000.0)?;
        keys.number("fine_size_m", &mut own.fine_size_m, 50.0..=20_000.0)?;
        keys.number("stretch", &mut own.stretch, 0.2..=10.0)?;
        keys.number("haze_m", &mut own.haze_m, 500.0..=500_000.0)?;
        keys.number("repeat_m", &mut own.repeat_m, 20_000.0..=400_000.0)?;
        keys.number("brightness", &mut own.brightness, 0.0..=20.0)?;
        keys.number("soft_light", &mut own.soft_light, 0.0..=5.0)?;
        if keys.get("sun_colour").is_some() {
            let mut hue = [0.0; 3];
            keys.colour("sun_colour", &mut hue)?;
            own.sun_colour = Some(hue);
        }
        keys.number("shade", &mut own.shade, 0.0..=1.0)?;
        keys.get("bank");
        for bank in tables(keys.table, "bank")? {
            own.banks.push(bank_of(bank)?);
        }
        if !own.banks.is_empty() && kind != Kind::Banks {
            return Err("a [[clouds.bank]] belongs to clouds of the kind \"banks\"".into());
        }
        if own.banks.len() > MOST_BANKS {
            return Err(format!(
                "it places {} clouds by hand, and the game draws {MOST_BANKS} at most",
                own.banks.len()
            ));
        }
        keys.get("thin");
        own.thin = Keys::of(keys.table, "thin")?.map(thin_of).transpose()?;
        keys.done()?;
        Ok(Some(own))
    }
}

fn bank_of(table: &Table) -> Result<Bank, String> {
    let keys = Keys::over(table, "[[clouds.bank]]".into());
    let needed = |key: &str| {
        (keys.get(key).and_then(number))
            .map(|_| ())
            .ok_or_else(|| format!("a [[clouds.bank]] has no `{key}`"))
    };
    needed("bearing_deg")?;
    needed("distance_m")?;
    let mut bank = Bank {
        bearing_deg: 0.0,
        wide_deg: 30.0,
        distance_m: 0.0,
        deep_m: 2500.0,
        height_m: 500.0,
        density: 1.0,
    };
    keys.number("bearing_deg", &mut bank.bearing_deg, -360.0..=360.0)?;
    keys.number("wide_deg", &mut bank.wide_deg, 1.0..=360.0)?;
    keys.number("distance_m", &mut bank.distance_m, 500.0..=100_000.0)?;
    keys.number("deep_m", &mut bank.deep_m, 100.0..=50_000.0)?;
    keys.number("height_m", &mut bank.height_m, 20.0..=15_000.0)?;
    keys.number("density", &mut bank.density, 0.0..=20.0)?;
    keys.done()?;
    Ok(bank)
}

fn thin_of(keys: Keys) -> Result<Thin, String> {
    let mut thin = Thin {
        amount: 1.0,
        height_m: 7000.0,
        streak_deg: 0.0,
        size_m: 34_000.0,
        sun_side: 0.0,
        fill: 0.02,
        broad: 0.0,
    };
    keys.number("amount", &mut thin.amount, 0.0..=20.0)?;
    keys.number("height_m", &mut thin.height_m, 1000.0..=30_000.0)?;
    keys.number("streak_deg", &mut thin.streak_deg, -360.0..=360.0)?;
    keys.number("size_m", &mut thin.size_m, 2000.0..=200_000.0)?;
    keys.number("sun_side", &mut thin.sun_side, 0.0..=1.0)?;
    keys.number("fill", &mut thin.fill, -1.0..=1.0)?;
    keys.number("broad", &mut thin.broad, 0.0..=1.0)?;
    keys.done()?;
    Ok(thin)
}

fn pair(item: &Item) -> Option<[f64; 2]> {
    let list = item.as_array()?;
    let part = |index: usize| {
        let value = list.get(index)?;
        value
            .as_float()
            .or_else(|| value.as_integer().map(|value| value as f64))
            .filter(|value| value.is_finite())
    };
    (list.len() == 2).then(|| Some([part(0)?, part(1)?]))?
}
