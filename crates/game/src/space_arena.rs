//! The space stage (`kjk play --stage space`): a landing pad in open space, to
//! fly the ships of kjk and of mods.
//!
//! The player stands on the pad beside a courier. A waystation with two dock
//! ports is 600 m away. The console's `vehicle` command calls more ships, and
//! enemies when it names a pilot. The stage runs as the arena does (`arena`): its
//! Jedi, its keys, and the same rules for who goes down.
//!
//! The stage is beside a station of a star system in the records, and its sky
//! shows that system (`space_sky`). A mod that changes the system changes the sky.

use std::collections::BTreeMap;

use asset_odyssey::texture::TextureIr;
use bevy::math::Quat;
use collision::nav::NavMesh;
use collision::{Brush, BrushWorld, Ground, Surface};
use sim::{InternId, LevelCraft};
use space_api::UniverseCatalog;

use crate::space_sky::Sky;
use crate::viewer::LoadedScene;

/// The stage's level name.
pub const NAME: &str = "space";

/// Where the player starts, in metres, and the way the player faces.
pub const SPAWN: [f32; 3] = [6.5, 4.4, 0.0];
pub const YAW: f32 = -90.0;

/// The pad: its two corners. Its top is where the player walks. The courier
/// floats beside it, so the pad begins where the ship's side ends.
const PAD: [[f32; 3]; 2] = [[1.0, 3.3, -1.5], [22.0, 20.0, 0.0]];

/// How high the kerb along the far edges of the pad is, and how thick.
const KERB: [f32; 2] = [1.1, 0.3];

/// `surfacemat.2da`'s metal row.
const METAL: u16 = 10;

/// Under this height a body that fell from the pad dies, and comes back on it.
const FALLEN: f32 = -80.0;

/// The courier's middle. The floor inside of it is level with the pad.
const COURIER: [f64; 3] = [0.0, 0.0, 1.0];

/// The waystation's middle. Its front dock port looks at the pad's side.
const STATION: [f64; 3] = [420.0, -430.0, 60.0];

/// Half the size of the sky's box, in metres. Everything of the stage is nearer.
const SKY_HALF: f32 = 60_000.0;

/// How far the camera sees, in metres.
const FAR: f32 = 20_000.0;

/// The light on a side that the star does not reach.
const SHADE: [f32; 3] = [0.24, 0.25, 0.29];

/// How far the pad leans against the plane of the planets, in degrees. The star
/// is that high over the pad.
const LEAN_DEG: f32 = 28.0;

/// The station that the stage is beside.
const BESIDE: &str = "kjk.space:station/halvane_waystation";

/// The brushes of the pad.
pub fn collision() -> BrushWorld {
    let [low, high] = PAD;
    let [tall, thick] = KERB;
    let brushes = [
        (low, high),
        // The far side, and the two sides that lead to it. The side along the
        // ship is open.
        ([low[0], high[1] - thick, 0.0], [high[0], high[1], tall]),
        ([high[0] - thick, low[1], 0.0], [high[0], high[1], tall]),
        ([low[0], low[1] + 4.0, 0.0], [low[0] + thick, high[1], tall]),
    ];
    (brushes.into_iter()).fold(BrushWorld::new(), |world, (low, high)| {
        let mut brush = Brush::cuboid(low, high);
        brush.surface = Surface {
            material: METAL,
            ground: Ground::Metal,
        };
        world.with(brush)
    })
}

/// The pad as a navigation mesh: one rectangle.
pub fn nav() -> NavMesh {
    let ([x0, y0, _], [x1, y1, _]) = (PAD[0], PAD[1]);
    let [a, b, c, d] = [[x0, y0, 0.0], [x1, y0, 0.0], [x1, y1, 0.0], [x0, y1, 0.0]];
    NavMesh::build(
        &[[a, b, c], [a, c, d]],
        sim::walk::CLEARANCE * collision::UNIT,
    )
}

/// Where the player comes in.
pub fn entry() -> sim::module::Spot {
    sim::module::Spot {
        position: SPAWN,
        yaw: YAW,
    }
}

/// The rules of the stage: those of the arena, with this stage's places.
pub fn rules() -> sim::arena::Rules {
    sim::arena::Rules {
        respawn: SPAWN,
        yaw: YAW,
        pit: FALLEN,
        ..crate::arena::rules()
    }
}

/// The ships that the stage starts with.
pub fn crafts() -> Vec<LevelCraft> {
    let craft = |name: &str, at, yaw_deg| LevelCraft {
        vehicle: InternId::of(name),
        at,
        yaw_deg,
        pilot: None,
    };
    vec![
        craft("kjk.vehicles:vehicle/courier", COURIER, 0.0),
        craft("kjk.vehicles:vehicle/waystation", STATION, 135.0),
    ]
}

/// Where the stage is in the galaxy: beside the station whose sky it has, at the start of the
/// galaxy's time. `None` for every other level.
#[cfg(feature = "wasm-mods")]
pub fn in_galaxy(level: &sim::Level) -> Option<sim::InGalaxy> {
    if level.name() != NAME {
        return None;
    }
    let (stars, beside) = (level.universe(), InternId::of(BESIDE));
    let half = LEAN_DEG.to_radians() / 2.0;
    let [x, w] = [half.sin(), half.cos()].map(f64::from);
    Some(sim::InGalaxy {
        spot: Some(space_api::Spot::In {
            system: stars.place(beside)?.system,
            at_mm: stars.place_mm(beside, 0)?,
        }),
        // The sky leans one way, so the stage leans the other way in the galaxy.
        rot: sim::DetQuat::nearest([-x, 0.0, 0.0, w]),
        galaxy_ms: 0,
    })
}

/// The stage as a scene: the pad, the sky at the start of the galaxy's time, and
/// the light of the star in it.
/// A mod can take the station out of the records. The sky is then missing.
pub fn scene(world: &BrushWorld, universe: &UniverseCatalog) -> LoadedScene {
    let (pad, textures) = crate::course::model(world);
    let mut textures: BTreeMap<String, TextureIr> = textures.into_iter().collect();
    let mut sun = None;
    let sky = Sky::seen_from(universe, InternId::of(BESIDE), 0).map(|sky| {
        let sky = sky.leaning(Quat::from_rotation_x(LEAN_DEG.to_radians()));
        sun = sky.sun();
        let (sky, pictures) = sky.model(NAME, SKY_HALF);
        textures.extend(pictures);
        sky
    });
    let (sin, cos) = YAW.to_radians().sin_cos();
    let start = Some((SPAWN, [cos, sin]));
    let mut scene = crate::viewer_ja::level_scene(
        NAME.into(),
        pad,
        sky,
        Vec::new(),
        textures,
        start,
        Vec::new(),
    );
    // The landing pad has no lightmap, so marking it static would make
    // `odyssey.wesl` skip ambient and sun light and leave it black.
    scene.models[0].is_static = false;
    // Only the star shines, and a little light comes from the gas around.
    if sun.is_some() {
        (scene.lit, scene.sun, scene.ambient) = (true, sun, SHADE);
    }
    let look = format!("view_far = {FAR:.1}\n");
    scene.look = crate::look_file::Look::parse(&look).ok().map(Into::into);
    scene
}
