//! Checks of what mods do to characters with `kjk.interact@1`: moves of two characters,
//! unconscious characters, stealth, noise and blows. The mod here is native code.

use std::sync::{Arc, Mutex};

use sim_core::SimId;
use sim_core::campaign::{Request, SessionRules};
use sim_core::cold_cx::ColdCx;
use sim_core::craft::ModHook;
use sim_core::events::topics;
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync};
use sim_core::interact::{
    ActorHook, ActorRow, FaintLeft, InteractRequest, PairFacing, PairedMove, actor_state,
    hold_flags,
};

use super::Id;
use super::mod_probes::Game;
use crate::action::Action;
use crate::combat::Sheet;
use crate::combat::fighter::Life;
use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
use crate::determinism::ground_point;
use crate::hooks::ModHooks;
use crate::input::Command;
use crate::math::{fmax, length, scale, sub};
use crate::module::{ObjectData, ObjectKind, Placement, Repute};
use crate::probe::{Checks, check};
use crate::{Level, WorldConfig};
use sim_world::Fighter;

pub fn probes() -> Checks {
    vec![
        ("a move of two characters", moves()),
        ("moves that a mod cannot begin", refusals()),
        ("damage and a move", hurt_in_a_move()),
        ("an unconscious enemy", faints()),
        ("the items of an unconscious enemy", loot()),
        ("an unconscious player", fainted_player()),
        ("stealth by a mod", stealth()),
        ("a noise", noise()),
        ("a silent blow", silence()),
        ("a mod works for its characters", turns()),
    ]
}

const GUARD: &str = "guard";
/// A faction that is at war with nobody.
const NEUTRAL: u8 = 5;

/// An enemy at this place.
fn enemy(at: [f32; 2]) -> Post {
    Post {
        at,
        is_enemy: true,
        ..Post::default()
    }
}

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
    let floor = super::party_fights_probes::ground_nav(level);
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
    fn new(seats: u8, posts: &[Post]) -> Result<Self, String> {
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
    fn ask(&mut self, request: InteractRequest) {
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
    fn heard(&self) -> Vec<String> {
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
        let mut people = world.query::<(&Id, &mut super::Player)>();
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
    fn stand(&self, who: SimId) -> ([f32; 3], f32) {
        let entity = self.entity(who);
        let yaw = entity.player.as_ref().map_or(0.0, |body| body.view[1]);
        (entity.position, yaw)
    }
}

/// How far the origin of a body is above its soles, in units.
const SOLES: f32 = 24.125;

/// Runs forward at full speed.
fn forward() -> Command {
    Command {
        forward: 127,
        ..Command::default()
    }
}

fn paired(actors: [SimId; 2], duration_ms: u32) -> PairedMove {
    PairedMove {
        actors,
        offset_mm: [-900, 0, 0],
        facing: PairFacing::SameWay,
        duration_ms,
        animations: ["ja:BOTH_KYLE_PA_1", "ja:BOTH_PLAYER_PA_1"].map(str::to_string),
        flags: hold_flags::LOCK_MOVE | hold_flags::LOCK_TURN | hold_flags::SILENT,
    }
}

fn metres(a: [f32; 3], b: [f32; 3]) -> f32 {
    length(sub(a, b))
}

/// What came of a move of two players.
#[derive(Debug, PartialEq)]
struct Moved {
    begun: Vec<String>,
    /// How the two stood when the move began, and in its middle.
    from: [([f32; 3], f32); 2],
    still: [([f32; 3], f32); 2],
    anims: String,
    were_held: bool,
    ended: Vec<String>,
    are_free: bool,
    /// How far the first one walked after the move.
    walked: f32,
    hash: crate::SnapshotHash,
}

fn move_of_two(is_reloaded: bool) -> Result<Moved, String> {
    let mut stage = Stage::new(2, &[])?;
    let [a, b] = [stage.game.players[0], stage.game.players[1]];
    stage.put(a, [-4.0, 1.5], 0.0);
    stage.put(b, [-4.0, 0.0], 124.0);
    stage.heard();
    stage.ask(InteractRequest::Begin(paired([a, b], 800)));
    let begun = stage.heard();
    let from = [stage.stand(a), stage.stand(b)];
    let anims = [a, b].map(|who| {
        stage
            .entity(who)
            .player
            .as_ref()
            .map(|body| body.torso.anim)
    });
    for nth in 0..50 {
        stage.game.step_with([], |_| forward());
        if nth == 20 && is_reloaded {
            stage.game.reload()?;
        }
    }
    let still = [stage.stand(a), stage.stand(b)];
    let were_held = stage.fighter(a).lock.is_some() && stage.fighter(b).lock.is_some();
    for _ in 0..60 {
        stage.game.step_with([], |_| forward());
    }
    Ok(Moved {
        begun,
        from,
        still,
        anims: format!("{anims:?}"),
        were_held,
        ended: stage.heard(),
        are_free: stage.fighter(a).lock.is_none() && stage.fighter(b).lock.is_none(),
        walked: metres(stage.stand(a).0, still[0].0),
        hash: stage.game.last.hash(),
    })
}

/// Two players do a move together. A save in its middle changes nothing.
fn moves() -> Result<String, String> {
    let (whole, reloaded) = (move_of_two(false)?, move_of_two(true)?);
    let Moved { from, still, .. } = &whole;
    let apart = metres(from[0].0, from[1].0);
    let moved = fmax(metres(from[0].0, still[0].0), metres(from[1].0, still[1].0));
    let turned = (from[0].1 - from[1].1).abs();
    let is_same = whole == reloaded;
    check(
        whole.begun.len() == 1
            && whole.begun[0].starts_with("actor.held")
            && whole.were_held
            && (apart - 0.9).abs() < 0.06
            && moved < 0.05
            && turned < 0.5
            && whole.ended == ["actor.released reason=time"]
            && whole.are_free
            && whole.walked > 0.2
            && is_same,
        format!(
            "{:?}. The first stands {apart:.2} m from the second, and they look {turned:.1}° apart. Their animations are {}. In 400 ms with the keys held they moved {moved:.3} m. Then {:?}, and the first walks {:.2} m. A save in the middle changes nothing: {is_same}",
            whole.begun, whole.anims, whole.ended, whole.walked
        ),
    )
}

/// What a move needs: two free characters close to each other who see each other, animations that
/// exist, and room beside the second one.
fn refusals() -> Result<String, String> {
    let post = Post {
        at: [1.0, -3.0],
        ..Post::default()
    };
    let mut stage = Stage::new(2, &[post])?;
    let [a, b] = [stage.game.players[0], stage.game.players[1]];
    let guard = stage.guards[0];
    stage.put(a, [-1.0, -3.0], 0.0);
    stage.put(b, [-6.5, 1.0], 34.0);
    stage.heard();
    let mut said: Vec<(&str, String)> = Vec::new();
    let mut ask = |stage: &mut Stage, what: &'static str, request: InteractRequest| {
        stage.ask(request);
        let heard = stage.heard().join(" ");
        let reason = (heard.split_whitespace()).find_map(|fact| fact.strip_prefix("reason="));
        said.push((what, reason.unwrap_or("none").to_string()));
    };
    let begin = InteractRequest::Begin;
    ask(&mut stage, "far", begin(paired([a, b], 800)));
    // The guard stands behind the wall in the middle of the ground.
    ask(&mut stage, "wall", begin(paired([a, guard], 800)));
    stage.put(b, [-1.0, -2.0], 34.0);
    let unknown = PairedMove {
        animations: ["ja:BOTH_NOTHING".to_string(), String::new()],
        ..paired([a, b], 800)
    };
    ask(&mut stage, "animation", begin(unknown));
    // Two metres in front of the second one is the other side of the wall.
    let inside = PairedMove {
        offset_mm: [2_000, 0, 0],
        ..paired([a, b], 800)
    };
    ask(&mut stage, "room", begin(inside));
    ask(&mut stage, "long", begin(paired([a, b], 10_001)));
    ask(&mut stage, "alone", begin(paired([a, a], 800)));
    ask(&mut stage, "begins", begin(paired([a, b], 800)));
    ask(&mut stage, "twice", begin(paired([b, a], 800)));
    ask(&mut stage, "wake", InteractRequest::Wake { who: a });
    ask(&mut stage, "cancel", InteractRequest::Cancel { who: b });
    let nobody = SimId(999_999);
    ask(
        &mut stage,
        "nobody",
        InteractRequest::Cancel { who: nobody },
    );
    let are_free = stage.fighter(a).lock.is_none() && stage.fighter(b).lock.is_none();
    let wanted = [
        ("far", "too_far"),
        ("wall", "sight"),
        ("animation", "animation"),
        ("room", "room"),
        ("long", "not_now"),
        ("alone", "not_now"),
        ("begins", "none"),
        ("twice", "held"),
        ("wake", "not_now"),
        ("cancel", "mod"),
        ("nobody", "holder"),
    ];
    let said_words = said.iter().map(|(what, why)| (*what, why.as_str()));
    check(
        said_words.eq(wanted) && are_free,
        format!("{said:?}. Both are free at the end: {are_free}"),
    )
}

/// A blow by a third character breaks one move and does nothing in another. The third character is
/// neutral. The player cannot strike a friend.
fn hurt_in_a_move() -> Result<String, String> {
    let posts = [([-4.0, 0.0], true), ([-6.0, 4.0], false)];
    let posts = posts.map(|(at, is_enemy)| Post {
        at,
        is_enemy,
        ..Post::default()
    });
    let run = |flags: u16, by_partner: bool| -> Result<(i32, String), String> {
        let mut stage = Stage::new(1, &posts)?;
        let a = stage.game.players[0];
        let [b, guard] = [stage.guards[0], stage.guards[1]];
        stage.put(a, [-4.0, 1.5], 0.0);
        let mut held = paired([a, b], 800);
        held.flags |= flags;
        stage.ask(InteractRequest::Begin(held));
        let before = stage.fighter(b).hp;
        stage.heard();
        stage.ask(InteractRequest::Blow {
            by: if by_partner { a } else { guard },
            to: b,
            damage: 3,
            is_silent: false,
        });
        stage.game.steps(3);
        Ok((before - stage.fighter(b).hp, stage.heard().join(", ")))
    };
    let broken = run(hold_flags::BREAK_ON_DAMAGE, false)?;
    let by_partner = run(hold_flags::BREAK_ON_DAMAGE, true)?;
    let safe = run(hold_flags::INVULNERABLE, false)?;
    let hurt = run(hold_flags::INVULNERABLE, true)?;
    let friends = {
        let mut stage = Stage::new(2, &[])?;
        let [a, b] = [stage.game.players[0], stage.game.players[1]];
        stage.heard();
        stage.ask(InteractRequest::Blow {
            by: a,
            to: b,
            damage: 3,
            is_silent: false,
        });
        stage.heard().join(", ")
    };
    let released = "actor.released reason=damage".to_string();
    check(
        broken == (300, released)
            && by_partner == (300, String::new())
            && safe == (0, String::new())
            && hurt == (300, String::new())
            && friends.ends_with("reason=rules"),
        format!(
            "In hundredths of a point: a third character breaks a move {broken:?}, and the partner does not {by_partner:?}. In a move that nothing else can hurt, a third character does {safe:?} and the partner {hurt:?}. A blow against a friend: {friends}"
        ),
    )
}

/// An enemy in a fight faints. It is no part of the fight any more, it wakes up after its time or
/// by damage, and a blow can kill it.
fn faints() -> Result<String, String> {
    let post = enemy([-2.0, 0.0]);
    let faint = |who, duration_ms, wakes_on_damage| InteractRequest::Faint {
        who,
        duration_ms,
        wakes_on_damage,
    };
    let blow = |by, to, damage| InteractRequest::Blow {
        by,
        to,
        damage,
        is_silent: true,
    };
    let mut stage = Stage::new(1, &[post])?;
    let player = stage.game.players[0];
    let guard = stage.guards[0];
    stage.put(player, [-4.0, 0.0], 34.0);
    stage.ask(InteractRequest::Blow {
        by: player,
        to: guard,
        damage: 1,
        is_silent: false,
    });
    stage.game.steps(3);
    let fought = stage.fighter(guard).combat_until > 0;
    stage.heard();
    stage.ask(faint(guard, Some(1_000), false));
    let begun = stage.heard().join(", ");
    let lies = stage.fighter(guard).life == Life::Unconscious;
    let (at, hp) = (stage.entity(guard).position, stage.fighter(guard).hp);
    stage.game.steps(50);
    stage.game.reload()?;
    // A blow does not wake it.
    stage.ask(blow(player, guard, 5));
    stage.game.steps(20);
    let took = hp - stage.fighter(guard).hp;
    let slept = stage.fighter(guard).life == Life::Unconscious;
    let stayed = metres(at, stage.entity(guard).position);
    stage.game.steps(60);
    let woken = stage.heard().join(", ");
    let awake = stage.fighter(guard).life == Life::Alive;
    // Now damage wakes it.
    stage.ask(faint(guard, None, true));
    stage.game.steps(1_000);
    let long = stage.fighter(guard).life == Life::Unconscious;
    stage.ask(blow(player, guard, 1));
    stage.game.steps(3);
    let again = stage.heard().join(", ");
    // The last blow kills it while it lies there.
    stage.ask(faint(guard, None, false));
    stage.ask(blow(player, guard, 500));
    stage.game.steps(3);
    let killed = stage.heard().join(", ");
    let dead = stage.fighter(guard).life == Life::Dead;
    check(
        fought
            && lies
            && slept
            && took == 500
            && stayed < 0.2
            && awake
            && long
            && dead
            && begun.starts_with("actor.unconscious")
            && woken == "actor.woke reason=time"
            && again.contains("actor.woke reason=damage")
            && killed.contains("character.died"),
        format!(
            "The enemy fought ({fought}), then {begun}. It lay still ({stayed:.2} m), and a blow took {took} hundredths of a point and did not wake it ({slept}). Then {woken}. Eight seconds after it fainted again it still slept ({long}), until {again}. A last blow: {killed}, and it is dead ({dead})"
        ),
    )
}

/// The goods that an unconscious enemy carries lie in a bag beside it. What it wears stays on it,
/// and so does what it would never drop. The empty bag disappears.
fn loot() -> Result<String, String> {
    let mut stage = Stage::new(1, &[enemy([-2.0, 0.0])])?;
    let player = stage.game.players[0];
    let guard = stage.guards[0];
    // One blade to take, one that the enemy keeps, and one in its hand.
    for (is_droppable, slot) in [(true, None), (false, None), (true, Some(4))] {
        let blade = stage.game.give(guard.0, "blade", 1, false)?;
        let mut state = stage.game.world.script_state().clone();
        if let Some(mut item) = state.items.get_mut(&blade) {
            (item.droppable, item.slot) = (is_droppable, slot);
        }
        stage.game.world.set_script_state(state);
    }
    stage.put(player, [-3.2, 0.0], 0.0);
    let had = stage.game.count(guard.0, "blade");
    let bags = |stage: &Stage| -> Vec<(u32, SimId)> {
        let objects = crate::Instances::in_snapshot(stage.game.world.level(), &stage.game.last);
        let all = stage.game.last.entities.iter().filter_map(|entity| {
            let data = objects.of_entity(entity)?;
            let crate::Kind::Object(_, index) = entity.kind else {
                return None;
            };
            crate::world::remains::bag_row(&data.template).map(|_| (index, entity.id))
        });
        all.collect()
    };
    let faint = InteractRequest::Faint {
        who: guard,
        duration_ms: Some(3_000),
        wakes_on_damage: false,
    };
    stage.ask(faint.clone());
    stage.game.steps(3);
    let made = bags(&stage);
    let [(bag, _)] = made[..] else {
        return Err(format!("the bags are {made:?}"));
    };
    let kept = stage.game.count(guard.0, "blade");
    for action in [Action::Open(bag), Action::TakeAll(bag), Action::Close(bag)] {
        stage.game.step([(0, action)]);
        stage.game.steps(3);
    }
    let party = stage.game.count(crate::inventory::PARTY, "blade");
    let left = bags(&stage).len();
    stage.game.steps(400);
    let is_awake = stage.fighter(guard).alive();
    // It has nothing more to give.
    stage.ask(faint);
    stage.game.steps(3);
    let again = bags(&stage).len();
    let still = stage.game.count(guard.0, "blade");
    check(
        [had, kept, party, still] == [3, 2, 1, 2] && [left, again] == [0, 0] && is_awake,
        format!(
            "The enemy has {had} blades. Unconscious, it keeps {kept}, and the party takes {party} out of the bag. {left} bags are left. The enemy wakes up: {is_awake}. The next time it leaves {again} bags and keeps {still} blades"
        ),
    )
}

/// A player faints and is woken by the mod. The game is not lost meanwhile.
fn fainted_player() -> Result<String, String> {
    let mut stage = Stage::new(1, &[])?;
    let player = stage.game.players[0];
    stage.heard();
    stage.ask(InteractRequest::Faint {
        who: player,
        duration_ms: Some(4_000),
        wakes_on_damage: false,
    });
    let from = stage.stand(player).0;
    let mut hold = None;
    for nth in 0..250 {
        stage.game.step_with([], |_| forward());
        if nth == 100 {
            hold = super::mod_interact::hold_of(&stage.game.world.world, player);
        }
    }
    let crawled = metres(from, stage.stand(player).0);
    let is_lost = stage.game.last.lost.is_some();
    stage.ask(InteractRequest::Wake { who: player });
    // It needs a moment to get up.
    stage.game.steps(250);
    let up = stage.stand(player).0;
    for _ in 0..125 {
        stage.game.step_with([], |_| forward());
    }
    let walked = metres(up, stage.stand(player).0);
    let heard = stage.heard();
    let left = hold.and_then(|hold| hold.faint);
    check(
        crawled < 0.3
            && !is_lost
            && walked > 1.0
            && matches!(left, Some(FaintLeft::Ms(3_000..=3_300)))
            && heard.len() == 2
            && heard[1] == "actor.woke reason=mod",
        format!(
            "{heard:?}. With the keys held the player moved {crawled:.2} m in 2 seconds, and after 800 ms the time left was {left:?}. The game was lost: {is_lost}. Then the player walked {walked:.2} m in a second"
        ),
    )
}

/// A mod hides a character that has no stealth unit.
fn stealth() -> Result<String, String> {
    let mut stage = Stage::new(1, &[])?;
    let player = stage.game.players[0];
    stage.heard();
    let hide = |enabled, force| InteractRequest::Stealth {
        who: player,
        enabled,
        force,
    };
    stage.ask(hide(true, false));
    let refused = stage.heard();
    let visible = !stage.fighter(player).covert.stealth;
    stage.ask(hide(true, true));
    stage.game.steps(250);
    let hidden = stage.fighter(player).covert.stealth;
    stage.game.reload()?;
    stage.game.steps(10);
    let kept = stage.fighter(player).covert.stealth;
    stage.ask(hide(false, false));
    let ends = !stage.fighter(player).covert.stealth;
    let heard = stage.heard();
    check(
        visible && hidden && kept && ends && refused.len() == 1 && heard.len() == 2,
        format!(
            "Without force: {refused:?}. With force the character was hidden after 2 seconds ({hidden}) and after a save ({kept}): {heard:?}"
        ),
    )
}

/// Enemies who hear a noise go to look. Others only hear it, and nobody too far away does.
fn noise() -> Result<String, String> {
    let posts = [([2.0, 3.0], true), ([3.0, -3.0], false), ([7.0, 5.0], true)];
    let posts = posts.map(|(at, is_enemy)| Post {
        at,
        is_enemy,
        ..Post::default()
    });
    let mut stage = Stage::new(1, &posts)?;
    let player = stage.game.players[0];
    stage.put(player, [-6.5, -5.0], 34.0);
    stage.heard();
    let at = ground_point(4.0, 0.0, 0.0);
    let far = |stage: &Stage| -> Vec<f32> {
        let guards = stage.guards.iter();
        guards
            .map(|who| metres(stage.entity(*who).position, at))
            .collect()
    };
    let before = far(&stage);
    stage.ask(InteractRequest::Noise {
        source: player,
        at_mm: at.map(|metres| (metres * 1000.0) as i32),
        radius_mm: 4_000,
    });
    let heard = stage.heard();
    stage.game.steps(500);
    let after = far(&stage);
    let nearer: Vec<f32> = before.iter().zip(&after).map(|(a, b)| a - b).collect();
    let goes = heard.iter().filter(|one| one.contains("goes=true")).count();
    check(
        heard.len() == 2 && goes == 1 && nearer[0] > 1.0 && nearer[1] < 0.5 && nearer[2] < 0.5,
        format!("{heard:?}. After 4 seconds they came nearer by {nearer:.1?} m"),
    )
}

/// A silent blow raises no alarm, and a loud one does.
fn silence() -> Result<String, String> {
    let run = |is_silent: bool| -> Result<(bool, bool), String> {
        let posts = [[4.0, 2.0], [5.5, 2.0]].map(enemy);
        let mut stage = Stage::new(1, &posts)?;
        // The player is on the other side of the wall.
        let player = stage.game.players[0];
        stage.put(player, [-6.5, -5.0], 34.0);
        stage.ask(InteractRequest::Blow {
            by: player,
            to: stage.guards[0],
            damage: 200,
            is_silent,
        });
        stage.game.steps(100);
        let is_dead = stage.fighter(stage.guards[0]).dead();
        let is_alarmed = stage.fighter(player).combat_until > 0;
        Ok((is_dead, is_alarmed))
    };
    let (silent, loud) = (run(true)?, run(false)?);
    check(
        silent == (true, false) && loud == (true, true),
        format!(
            "Whether the enemy is dead, and whether the attacker is in a fight: silent {silent:?}, loud {loud:?}"
        ),
    )
}

/// The calls of the hook for characters: the time since the last tick, and the rows.
type Calls = Arc<Mutex<Vec<(u32, Vec<ActorRow>)>>>;

struct Nurse(Calls);

impl ActorHook for Nurse {
    fn components(&self) -> &[u16] {
        &[1]
    }

    fn on_actors(
        &self,
        dt_ms: u32,
        actors: &[ActorRow],
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let mut calls = self.0.lock().expect("no check panicked");
        calls.push((dt_ms, actors.to_vec()));
        // On the tenth call it takes the component away from everybody.
        if calls.len() == 10 {
            for row in actors {
                cx.comp_remove(1, SimId(row.who))?;
            }
        }
        Ok(())
    }
}

/// The hook of a mod runs in every tick for the characters with its component, and not at all
/// while nobody has it. A component on a shop is no character.
fn turns() -> Result<String, String> {
    let calls = Calls::default();
    let own = Arc::clone(&calls);
    let mut game = Game::hooked(2, move |hooks| {
        hooks.components = ["other", "patient"]
            .iter()
            .zip(0u16..)
            .map(|(name, local_index)| ComponentDescriptor {
                mod_id: "probe.trader".to_string(),
                component_id: (*name).to_string(),
                size: ComponentSize::Fixed(4),
                sync: ComponentSync::AuthorityOnly,
                mod_index: 0,
                local_index,
            })
            .collect();
        hooks.actors.push(ModHook {
            mod_index: 0,
            mod_id: "probe.trader".to_string(),
            hook: Arc::new(Nurse(Arc::clone(&own))),
        });
    })?;
    game.steps(20);
    let idle = calls.lock().expect("no check panicked").len();
    let [a, b, shop] = [game.players[0], game.players[1], game.store];
    let tables = game.world.mod_components_mut();
    for (local_index, who) in [(0, a), (1, b), (1, shop)] {
        let table = tables.index_of(0, local_index).ok_or("no table")?;
        tables.set(table, who, vec![1, 0, 0, 0]);
    }
    game.steps(30);
    let calls = calls.lock().expect("no check panicked");
    let row = ActorRow {
        who: b.0,
        component: 1,
        state: actor_state::ALIVE,
        reserved: 0,
    };
    let is_right = calls.iter().all(|call| *call == (8, vec![row]));
    check(
        idle == 0 && calls.len() == 10 && is_right,
        format!(
            "Without the component there were {idle} calls in 20 ticks. With it there were {} calls until the mod took it away, and the first one was {:?}",
            calls.len(),
            calls.first()
        ),
    )
}
