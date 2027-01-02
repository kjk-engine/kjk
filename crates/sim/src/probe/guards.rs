//! The proving ground with players, guards and a mod, which the checks of `kjk.interact@1` play
//! (`sim_probes::interact_probes`). Those of `session` use it too.

use std::sync::Arc;

use sim_core::SimId;
use sim_core::campaign::{Request, SessionRules};
use sim_core::events::topics;
use sim_core::interact::InteractRequest;
use sim_world::{Fighter, Id, Player};

use super::mod_game::Game;
use crate::combat::Sheet;
use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
use crate::determinism::ground_point;
use crate::hooks::ModHooks;
use crate::math::scale;
use crate::module::{ObjectData, ObjectKind, Placement, Repute};
use crate::{Level, WorldConfig};

const GUARD: &str = "guard";
/// A faction that is at war with nobody.
const NEUTRAL: u8 = 5;

/// How a guard stands: its place, where it looks in degrees, and whether it is an enemy of the
/// players.
#[derive(Clone, Copy, Default)]
pub struct Post {
    pub at: [f32; 2],
    pub yaw: f32,
    pub is_enemy: bool,
    /// More flags of its sheet (`combat::sheet::flags`).
    pub flags: u16,
}

/// The proving ground with these guards. Each has 60 vitality points and carries nothing.
fn with_guards(level: &Level, posts: &[Post]) -> Level {
    let mut data = (**level.module().expect("the ground has a module")).clone();
    for post in posts {
        let soldier = Sheet::dev_soldier();
        let sheet = Sheet {
            faction: if post.is_enemy { HOSTILE_1 } else { NEUTRAL },
            max_hp: 60,
            items: Default::default(),
            weapons: Default::default(),
            flags: soldier.flags | post.flags,
            ..soldier
        };
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            tag: GUARD.to_string(),
            sheet: Some(sheet),
            ..ObjectData::unknown(GUARD, ground_point(post.at[0], post.at[1], 0.0), post.yaw)
        }));
    }
    data.repute = Repute::at_war([PLAYER, HOSTILE_1]);
    let floor = super::ground_nav(level);
    let level = level.clone().with_module(data).with_nav(floor);
    level.with_stage_plugins(crate::default_stage_plugins())
}

/// The proving ground with players, guards and a mod.
pub struct Stage {
    pub game: Game,
    pub guards: Vec<SimId>,
}

impl Stage {
    /// A stage whose mod is the check itself.
    pub fn new(seats: u8, posts: &[Post]) -> Result<Self, String> {
        let config = WorldConfig {
            seats,
            ..WorldConfig::one_seat()
        };
        let on = |level: Level| with_guards(&level, posts);
        Self::of(Game::asking(config, SessionRules::default(), on)?, posts)
    }

    /// A stage with the mods of a profile. `on` changes the level before the game begins.
    pub fn with_mods(
        config: WorldConfig,
        mods: Arc<dyn ModHooks>,
        posts: &[Post],
        on: impl FnOnce(Level) -> Level,
    ) -> Result<Self, String> {
        let on = |level: Level| on(with_guards(&level, posts));
        Self::of(Game::with_mods_in(config, mods, on)?, posts)
    }

    fn of(game: Game, posts: &[Post]) -> Result<Self, String> {
        let objects = crate::Instances::in_snapshot(game.world.level(), &game.last);
        let guards = game.last.entities.iter().filter(|entity| {
            let data = objects.of_entity(entity);
            data.is_some_and(|data| data.tag == GUARD)
        });
        let guards: Vec<SimId> = guards.map(|entity| entity.id).collect();
        if guards.len() != posts.len() {
            return Err(format!("{} of {} guards", guards.len(), posts.len()));
        }
        Ok(Self { game, guards })
    }

    /// The mod asks for this. It happens at the end of the next tick, and the mod hears of it in
    /// the tick after that.
    pub fn ask(&mut self, request: InteractRequest) {
        self.game.ask(Request::Interact(request));
        self.game.steps(2);
    }

    pub fn entity(&self, who: SimId) -> &crate::EntityState {
        let mut all = self.game.last.entities.iter();
        all.find(|entity| entity.id == who)
            .expect("the character is there")
    }

    pub fn fighter(&self, who: SimId) -> &Fighter {
        let fighter = self.entity(who).fighter.as_ref();
        fighter.expect("a character has a fighter")
    }

    /// The events about characters since the last call, without the arrivals and the rounds of
    /// a fight.
    pub fn heard(&self) -> Vec<String> {
        let own = [
            topics::ACTOR_HELD,
            topics::ACTOR_RELEASED,
            topics::ACTOR_UNCONSCIOUS,
            topics::ACTOR_WOKE,
            topics::ACTOR_STEALTH,
            topics::ACTOR_HEARD,
            topics::CHARACTER_DIED,
            topics::CHANGE_REFUSED,
        ];
        let all = self.game.heard().into_iter();
        let all = all.filter(|(topic, _)| own.contains(&topic.as_str()));
        all.map(|(topic, facts)| format!("{topic} {facts}"))
            .collect()
    }

    /// Puts a character somewhere on the ground, looking to `yaw` degrees.
    pub fn put(&mut self, who: SimId, at: [f32; 2], yaw: f32) {
        let world = &mut self.game.world.world;
        let feet = scale(ground_point(at[0], at[1], 0.0), 1.0 / collision::UNIT);
        let mut people = world.query::<(&Id, &mut Player)>();
        for (id, mut player) in people.iter_mut(world) {
            if id.0 == who {
                player.0.origin = [feet[0], feet[1], feet[2] + SOLES];
                player.0.velocity = [0.0; 3];
                player.0.set_view([0.0, yaw, 0.0]);
            }
        }
        self.game.steps(1);
    }

    /// How a player stands: its place in metres and where it looks, in degrees.
    pub fn stand(&self, who: SimId) -> ([f32; 3], f32) {
        let entity = self.entity(who);
        let yaw = entity.player.as_ref().map_or(0.0, |body| body.view[1]);
        (entity.position, yaw)
    }
}

/// How far the origin of a body is above its soles, in units.
const SOLES: f32 = 24.125;
