//! Modules for the sessions. They need no files of a game.

use std::sync::Arc;

use collision::nav::NavMesh;
use collision::{BoxWorld, UNIT};
use sim::Level;
use sim::combat::sheet::{Sheet, factions, flags};
use sim::module::{Body, ModuleData, ObjectData, Placement, Repute, Spot};
use sim::trace::{Missing, duel_anims};

/// A creature that walks and fights: its name, its row in `appearance.2da`, its
/// faction, and where it stands, in metres.
pub fn creature(name: &str, appearance: u16, faction: u8, at: [f32; 3]) -> ObjectData {
    ObjectData {
        name: name.into(),
        faction,
        sheet: Some(Sheet {
            faction,
            ..Sheet::dev_jedi()
        }),
        body: Some(Body {
            appearance,
            size: 3,
            movement: 0,
            walk_mps: 1.5,
            run_mps: 4.0,
            head_arc_h: 0.0,
            bag: 0,
            destroy_ms: 5_000,
            fade_ms: None,
            bulk: None,
        }),
        ..ObjectData::unknown(name, at, 0.0)
    }
}

/// The faction of creatures that attack the players (`module`).
pub const FOES: u8 = factions::HOSTILE_1;
/// The faction of creatures that attack nobody.
pub const NEUTRAL: u8 = factions::NEUTRAL;

/// `count` creatures of `faction` that cannot die. They stand in rows of 4, 2 m
/// apart, from `at` on.
pub fn group(name: &str, count: u8, faction: u8, [x, y, z]: [f32; 3]) -> Vec<ObjectData> {
    let one = |n: u8| {
        let [right, far] = [f32::from(n / 4), f32::from(n % 4)].map(|steps| steps * 2.0);
        let at = [x + right, y + far, z];
        let mut one = creature(&format!("{name} {n}"), 41, faction, at);
        let sheet = one.sheet.as_mut().expect("a creature that fights");
        sheet.flags |= flags::IMMORTAL;
        one
    };
    (0..count).map(one).collect()
}

/// What a player has whose character fights and cannot die.
pub fn immortal() -> Sheet {
    Sheet {
        flags: flags::IMMORTAL,
        ..Sheet::dev_jedi()
    }
}

/// `level` as the module `name` with these creatures. The level has the name of the module, as in
/// the games, because the universe finds the area of a module by it. They find their way on the
/// floor between the corners `low` and `high`, at the height `z`. Those of the
/// faction `FOES` attack the players. All of it is in metres.
pub fn module(
    level: Level,
    name: &str,
    ([left, near], [right, far], z): ([f32; 2], [f32; 2], f32),
    creatures: Vec<ObjectData>,
) -> Level {
    let [a, b, c, d] =
        [[left, near], [right, near], [right, far], [left, far]].map(|[x, y]| [x, y, z]);
    let floor = NavMesh::build(&[[a, b, c], [a, c, d]], sim::walk::CLEARANCE * UNIT);
    let ground = sim::determinism::proving_ground();
    let ground = ground.module().expect("it is a module");
    let level = level.renamed(name);
    level.with_nav(floor).with_module(ModuleData {
        name: name.into(),
        entry: Spot {
            position: [-5.0, 0.0, z],
            yaw: 0.0,
        },
        placements: creatures.into_iter().map(Placement::Own).collect(),
        repute: Repute::at_war([factions::PLAYER, FOES]),
        ..ModuleData::clone(ground)
    })
}

/// A flat floor of 120 by 120 metres at the height `z`, with nothing on it. The
/// characters have a skeleton, so their lightsabers have a place and hit.
pub fn plain(z: f32) -> Level {
    let floor = BoxWorld::floor(60.0, z, 1.0);
    let anims = duel_anims(&Missing::None).expect("the skeleton of the probes");
    Level::new("plain", Arc::new(floor), Arc::new(anims))
}
