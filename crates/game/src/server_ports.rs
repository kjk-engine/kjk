//! The ports of a server without game files (`server_port`, docs/SERVER.md), as a player's game
//! shows them: a wide field under the sky, with a mark on every place where ships land. A port on
//! a planet or a moon has day and night (`port_sky`). That of a station has a lamp and the stars.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::texture::TextureIr;
use collision::{Brush, BrushWorld};
use level_data::area::Sun;
use server_port::cells::Made;
use server_port::{GROUND_M, THICK_M};
use sim::hooks::ModHooks;
use sim::{InternId, Level};

use crate::lifecycle::Installer;
use crate::port_sky::{self, NIGHT_SHADE, Site};
use crate::space_sky::Sky;
use crate::space_view::{FAR, SHADE, SKY_HALF};
use crate::viewer::LoadedScene;

/// The way that a player looks at the start, in degrees. The ships are there.
pub const YAW: f32 = 90.0;

/// The mark of a landing place goes so many metres to each side, and it is so high that the
/// ground does not flicker through it.
const MARK_M: [f32; 3] = [7.0, 10.0, 0.02];

/// The lamp over the field. A port on a planet has it at night.
pub const LAMP: Sun = Sun {
    at: [4.0e6, -3.0e6, 8.0e6],
    colour: [1.0, 0.96, 0.9],
    multiplier: 1.0,
    radius: 1.0e9,
};

/// The mods of the player's game.
type Mods = Option<Arc<dyn ModHooks>>;

/// The level of the port `name`, from the records of the player's game. The mods of the player
/// can add vehicles or star systems that the server does not have. Then there is no level.
pub fn level(installer: &Installer, name: &str) -> Result<Level, String> {
    let install = installer.install();
    let level = install.port(name, Arc::clone(&installer.anims))?;
    let level = own(installer, &install.mods()?, level);
    match server_port::has_tables(name) {
        true => Ok(level.with_tables_of(installer.port_tables()?)),
        false => Ok(level),
    }
}

/// The ports of the planets in the world of the space stage, each with the record of its landing
/// places, and those in the generated star systems.
pub fn of_the_stage(installer: &Arc<Installer>) -> Result<(Vec<(InternId, Level)>, Made), String> {
    let install = installer.install();
    let ports = install.stage_ports(Arc::clone(&installer.anims))?;
    let mods = install.mods()?;
    let levels = ports.planets().iter().map(|planet| {
        let level = own(installer, &mods, ports.level(planet));
        (server_port::site(planet), level)
    });
    let levels = levels.collect();
    let (stars, installer) = (Arc::clone(ports.stars()), Arc::clone(installer));
    let made = move |name: &str| Some(own(&installer, &mods, ports.made(name)?));
    Ok((levels, Made::of(&stars, made)))
}

/// The port on `planet` in the world of the space stage. `planet` is the id of a record, or the
/// last part of it, such as `dantooine`.
pub fn on(installer: &Installer, planet: &str) -> Result<Level, String> {
    let install = installer.install();
    let ports = install.stage_ports(Arc::clone(&installer.anims))?;
    let is_meant = |id: &&String| *id == planet || id.rsplit('/').next() == Some(planet);
    let Some(id) = ports.planets().iter().find(is_meant) else {
        return Err(format!("there is no port on `{planet}`"));
    };
    Ok(own(installer, &install.mods()?, ports.level(id)))
}

/// `level` with the fights and the mods of the player's game.
fn own(installer: &Installer, mods: &Mods, level: Level) -> Level {
    let level = level
        .with_combat_modes(installer.combat_modes().clone())
        .with_odyssey_only(installer.odyssey_only())
        .with_mods(mods.clone());
    match installer.stage_plugins() {
        Some(plugins) => level.with_stage_plugins(Arc::clone(plugins)),
        None => level,
    }
}

/// The port `level` as a scene. The galaxy's time is `galaxy_ms` at first.
pub fn scene(level: &Level, galaxy_ms: u64) -> LoadedScene {
    let name = level.name();
    let slab = |low, high| Brush::cuboid(low, high);
    let ground = slab([-GROUND_M, -GROUND_M, -THICK_M], [GROUND_M, GROUND_M, 0.0]);
    let [wide, long, high] = MARK_M;
    let marks = server_port::landings()
        .map(|[x, y]| slab([x - wide, y - long, -high], [x + wide, y + long, high]));
    let world = marks.fold(BrushWorld::new().with(ground), BrushWorld::with);
    let (field, textures) = crate::course::model(&world);
    let mut textures: BTreeMap<String, TextureIr> = textures.into_iter().collect();
    let sky = Site::of(level).and_then(|site| site.sky(galaxy_ms));
    let sky = sky.unwrap_or_else(Sky::between_the_stars);
    let light = port_sky::light(&sky);
    let (sky, pictures) = sky.model(name, SKY_HALF);
    textures.extend(pictures);
    let (sin, cos) = YAW.to_radians().sin_cos();
    let start = Some(([0.0; 3], [cos, sin]));
    let mut scene = crate::viewer_ja::level_scene(
        name.into(),
        field,
        Some(sky),
        Vec::new(),
        textures,
        start,
        Vec::new(),
    );
    // The field has no lightmap, and a static model without one stays black.
    scene.models[0].is_static = false;
    scene.lit = true;
    (scene.sun, scene.ambient) = match light {
        Some(light) => (Some(light.sun), NIGHT_SHADE),
        None => (Some(LAMP), SHADE),
    };
    scene.sky_at = Some(sim::InGalaxy {
        spot: None,
        rot: sim::DetQuat::IDENTITY,
        galaxy_ms,
    });
    let look = format!("view_far = {FAR:.1}\n");
    scene.look = crate::look_file::Look::parse(&look).ok().map(Into::into);
    scene
}
