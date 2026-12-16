//! What an area's weather is made of, read while the area loads: what its
//! lightning plays (the flashes and their light), and the square round the
//! camera its particles fold into. The weather itself is drawn by
//! rendering (`weather`).

use asset_odyssey::module::AreaWeather;
use audio::Clip;
use bevy::prelude::*;
use fmt_odyssey::mdl::{
    CONTROLLER_LIGHT_COLOR as LIGHT_COLOUR, CONTROLLER_LIGHT_MULTIPLIER as LIGHT_MULTIPLIER,
    CONTROLLER_LIGHT_RADIUS as LIGHT_RADIUS, Controller, Node,
};
use vfs::Game;
use vfs::resolver::Resolver;

/// The side of the square the particles are folded into.
pub(crate) const SQUARE_M: f32 = 10.0;

/// The model whose light a flash is, and that light's node.
pub(crate) const LIGHTNING_MODEL: &str = "fx_lightning01";

const LIGHTNING_LIGHT: &str = "auroralight01";

/// What an area's lightning plays: `fx_lightning01`'s light (its radius and
/// multiplier), its flash clips (`flash01` to `flash03`) and TSL's thunder,
/// decoded, by resref.
pub struct Lightning {
    pub radius: f32,
    pub multiplier: f32,
    pub flashes: Vec<FlashClip>,
    pub thunder: Vec<(String, Clip)>,
}

/// A flash clip: its length (s) and the colour keys of its light (time,
/// RGB).
#[derive(Debug, Clone, PartialEq)]
pub struct FlashClip {
    pub length: f32,
    pub colours: Vec<(f32, [f32; 3])>,
}

impl Lightning {
    /// Flash clip `clip` (1 to 3).
    pub(crate) fn clip(&self, clip: u8) -> Option<&FlashClip> {
        self.flashes.get(usize::from(clip).checked_sub(1)?)
    }
}

/// What an area with `weather` lightning plays; none without a chance of
/// it. The light is `fx_lightning01`'s; the thunder TSL's alone.
pub(crate) fn lightning(
    resolver: &Resolver,
    game: Game,
    weather: &AreaWeather,
) -> Option<Lightning> {
    if weather.lightning == 0 {
        return None;
    }
    let model = crate::viewer::parsed(resolver, LIGHTNING_MODEL)
        .ok()
        .flatten();
    let light = model
        .as_ref()
        .and_then(|model| named(&model.root, LIGHTNING_LIGHT));
    let rest = |kind: u32| {
        light
            .and_then(|light| controller(light, kind))
            .and_then(|controller| {
                crate::model_fx::rows(controller)
                    .first()?
                    .1
                    .first()
                    .copied()
            })
    };
    let flashes = (1..=3)
        .map_while(|clip| {
            let name = format!("flash{clip:02}");
            let animation = model
                .as_ref()?
                .animations
                .iter()
                .find(|animation| animation.name.eq_ignore_ascii_case(&name))?;
            let colours = named(&animation.root, LIGHTNING_LIGHT)
                .and_then(|light| controller(light, LIGHT_COLOUR))
                .map_or_else(Vec::new, crate::model_fx::rows)
                .into_iter()
                .filter_map(|(time, rgb)| Some((time, <[f32; 3]>::try_from(rgb.get(..3)?).ok()?)))
                .collect();
            Some(FlashClip {
                length: animation.length,
                colours,
            })
        })
        .collect();
    let thunder = THUNDER
        .iter()
        .filter(|_| game == Game::Kotor2)
        .filter_map(|resref| {
            let clip = crate::sound::kotor_file(resolver, resref)
                .ok_or_else(|| "not found".to_string())
                .and_then(|bytes| Clip::kotor(&bytes))
                .inspect_err(|why| warn!(target: "sound", "{resref}: {why}"))
                .ok()?;
            Some((resref.to_string(), clip))
        })
        .collect();
    Some(Lightning {
        radius: rest(LIGHT_RADIUS).unwrap_or(0.0),
        multiplier: rest(LIGHT_MULTIPLIER).unwrap_or(1.0),
        flashes,
        thunder,
    })
}

/// The node `name` at or under `node`.
pub(crate) fn named<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    if node.name.eq_ignore_ascii_case(name) {
        return Some(node);
    }
    node.children.iter().find_map(|child| named(child, name))
}

fn controller(node: &Node, kind: u32) -> Option<&Controller> {
    node.controllers
        .iter()
        .find(|controller| controller.kind == kind)
}

/// A weather particle's place folded into the 10 m square round `centre` (x and y).
pub(crate) fn wrapped(at: Vec3, centre: Vec2) -> Vec3 {
    let half = SQUARE_M / 2.0;
    let fold = |v: f32, c: f32| (v - c + half).rem_euclid(SQUARE_M) - half + c;
    Vec3::new(fold(at.x, centre.x), fold(at.y, centre.y), at.z)
}

/// TSL's thunder by its pair: close (with a flash), then distant.
pub(crate) const THUNDER: [&str; 4] = [
    "as_wt_thundercl1",
    "as_wt_thundercl2",
    "as_wt_thunderds1",
    "as_wt_thunderds2",
];
