//! The ports of a server without game files (`server_port`, docs/SERVER.md), as a player's game
//! shows them: a wide field under the stars, with a mark on every place where ships land.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::texture::TextureIr;
use collision::{Brush, BrushWorld};
use level_data::area::Sun;
use server_port::{GROUND_M, THICK_M};
use sim::{InternId, Level};

use crate::lifecycle::Installer;
use crate::space_sky::Sky;
use crate::space_view::{FAR, SHADE, SKY_HALF};
use crate::viewer::LoadedScene;

/// The way that a player looks at the start, in degrees. The ships are there.
pub const YAW: f32 = 90.0;

/// The mark of a landing place goes so many metres to each side, and it is so high that the
/// ground does not flicker through it.
const MARK_M: [f32; 3] = [7.0, 10.0, 0.02];

/// The lamp over the field.
const LAMP: Sun = Sun {
    at: [4.0e6, -3.0e6, 8.0e6],
    colour: [1.0, 0.96, 0.9],
    multiplier: 1.0,
    radius: 1.0e9,
};

/// The level of the port `name`, from the records of the player's game. The mods of the player
/// can add vehicles or star systems that the server does not have. Then there is no level.
pub fn level(installer: &Installer, name: &str) -> Result<Level, String> {
    let install = installer.install();
    Ok(own(
        installer,
        install.port(name, Arc::clone(&installer.anims))?,
    ))
}

/// The ports of the planets in the world of the space stage, each with the record of its landing
/// places.
pub fn of_the_stage(installer: &Installer) -> Result<Vec<(InternId, Level)>, String> {
    let install = installer.install();
    let ports = install.stage_ports(Arc::clone(&installer.anims))?;
    let levels = ports.planets().iter().map(|planet| {
        let level = own(installer, ports.level(planet));
        (server_port::site(planet), level)
    });
    Ok(levels.collect())
}

/// `level` with the fights of the player's game.
fn own(installer: &Installer, level: Level) -> Level {
    let level = level
        .with_combat_modes(installer.combat_modes().clone())
        .with_odyssey_only(installer.odyssey_only());
    match installer.stage_plugins() {
        Some(plugins) => level.with_stage_plugins(Arc::clone(plugins)),
        None => level,
    }
}

/// The port as a scene.
pub fn scene(name: &str) -> LoadedScene {
    let slab = |low, high| Brush::cuboid(low, high);
    let ground = slab([-GROUND_M, -GROUND_M, -THICK_M], [GROUND_M, GROUND_M, 0.0]);
    let [wide, long, high] = MARK_M;
    let marks = server_port::landings()
        .map(|[x, y]| slab([x - wide, y - long, -high], [x + wide, y + long, high]));
    let world = marks.fold(BrushWorld::new().with(ground), BrushWorld::with);
    let (field, textures) = crate::course::model(&world);
    let mut textures: BTreeMap<String, TextureIr> = textures.into_iter().collect();
    let (sky, pictures) = Sky::between_the_stars().model(name, SKY_HALF);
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
    (scene.lit, scene.sun, scene.ambient) = (true, Some(LAMP), SHADE);
    let look = format!("view_far = {FAR:.1}\n");
    scene.look = crate::look_file::Look::parse(&look).ok().map(Into::into);
    scene
}
