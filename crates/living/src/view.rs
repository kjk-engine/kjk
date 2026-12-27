//! What the people of a living area can tell of the world this step, and
//! what they do to it.

use std::collections::BTreeSet;

use bevy_ecs::prelude::*;
use collision::UNIT;
use sim_core::SimId;
use sim_world::combat::effects::{Lasting, Modifies};
use sim_world::combat::fighter::Life;
use sim_world::combat::idle::{Acting, ActingOrigin, DIES_IN, of_life};
use sim_world::combat::sheet::{factions, races};
use sim_world::math::{self, Vec3};
use sim_world::motion::{Anim, MotionState};
use sim_world::notice::{Notice, Notices, Sound};
use sim_world::object::LIVING_GOALS;
use sim_world::parley::{Hail, Parley, Say};
use sim_world::{
    Avatar, Clock, CombatLevel, ConversationHold, Fighting, Goal, Id, LEADER_SEAT, ModNavGoals,
    NavGoalEntry, Object, ObjectKind, PartyLeader, Player, SceneHeld, Seat, SeatsHeld, in_party,
    walk,
};

use crate::area::Area;
use crate::book::Entry;

/// How near its goal a walk ends (metres): the step into the place does the
/// rest.
pub const ARRIVES: f32 = 0.12;
/// How far up and down (metres) a point's floor is looked for.
pub const FLOOR: f32 = 2.5;
/// How long (ms) a blow with the fist takes.
const PUNCHES: u64 = 350;

/// Who somebody is to the living area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Resident(usize),
    Native(usize),
    /// One of the party whom no player leads.
    Companion,
    Other,
}

/// A character as it is at the start of the step (metres and degrees).
#[derive(Debug, Clone)]
pub struct Body {
    pub entity: Entity,
    pub id: u32,
    pub who: Who,
    /// It is a player's or goes with the players.
    pub party: bool,
    /// A player moves it, and companions follow it.
    pub leads: bool,
    pub at: Vec3,
    pub yaw: f32,
    pub speed: [f32; 2],
    pub alive: bool,
    pub floored: bool,
    /// Its weapon is out.
    pub armed: bool,
    /// What it has in its hands alarms people: it has only just taken it out,
    /// or used it a moment ago (`Day::notes_arms`).
    pub hot: bool,
    pub fights: bool,
    /// When it last fired or was last hit.
    pub loud: u64,
    /// It strikes with what it has in its hands, or with its fists.
    pub strikes: bool,
    /// When it last fired.
    pub fired: u64,
    /// It holds somebody in a Force power, such as lightning.
    pub casts: bool,
    pub talks: bool,
    /// Its walk does not get on.
    pub stuck: bool,
    /// It has a goal to walk to, and where that is (metres).
    pub goes: bool,
    pub goal: Option<Vec3>,
    /// It found no way to its goal.
    pub lost: bool,
    /// The next corners of its way.
    pub ahead: [Option<Vec3>; 2],
    /// A script or a conversation has it.
    pub taken: bool,
    /// All that the script does is to have it walk.
    pub strolls: bool,
    /// It makes one of the gestures that the area ignores.
    pub fidgets: bool,
}

impl Body {
    /// How far (metres, seen from above) `point` is, and which way.
    pub fn way(&self, point: Vec3) -> (f32, f32) {
        let (dx, dy) = (point[0] - self.at[0], point[1] - self.at[1]);
        (flat(dx, dy), math::atan2_deg(dy, dx))
    }

    /// How far apart the two are for their boxes, which never turn: the
    /// longer of the two ways along the axes.
    pub fn apart(&self, other: &Body) -> f32 {
        let along = |axis: usize| (other.at[axis] - self.at[axis]).abs();
        along(0).max(along(1))
    }

    /// How fast it walks (metres a second), also when it only sets out.
    pub fn fast(&self) -> f32 {
        const WALKS: f32 = 1.1;
        flat(self.speed[0], self.speed[1]).max(WALKS)
    }

    /// Whether it walks, and does not just shift where it stands.
    pub fn walks(&self) -> bool {
        const SHIFTS: f32 = 0.3;
        flat(self.speed[0], self.speed[1]) > SHIFTS
    }

    /// In how many seconds, `soon` at most, it comes nearer to `other` than
    /// `room` (metres, along the axes) on the straight way to `to`, when the
    /// other goes on as it does now. One who is that near already does so
    /// only when it comes nearer still.
    pub fn meets(&self, other: &Body, to: Vec3, room: f32, soon: f32) -> Option<f32> {
        let way = [to[0] - self.at[0], to[1] - self.at[1]];
        let long = flat(way[0], way[1]).max(0.01);
        let goes = if other.walks() { other.speed } else { [0.0; 2] };
        let gap = [0, 1].map(|axis| other.at[axis] - self.at[axis]);
        let speed = [0, 1].map(|axis| way[axis] / long * self.fast() - goes[axis]);
        let farther = usize::from(gap[1].abs() > gap[0].abs());
        let nears = self.apart(other) >= room || gap[farther] * speed[farther] > 0.0;
        within(gap, speed, room, soon.min(long / self.fast())).filter(|_| nears)
    }

    /// How far round from the way it faces `yaw` is (degrees, to the left
    /// above 0).
    pub fn off(&self, yaw: f32) -> f32 {
        turn(self.yaw, yaw)
    }

    /// The point `near` metres from it, `round` degrees to the left of
    /// `other`'s side.
    pub fn beside(&self, other: &Body, near: f32, round: f32) -> Vec3 {
        let (_, yaw) = self.way(other.at);
        let (sin, cos) = math::sin_cos_deg(yaw + round);
        let [x, y, z] = self.at;
        [x + cos * near, y + sin * near, z]
    }

    /// Whether it points at `other` with what it has in its hands: they are
    /// no farther `round` (degrees) from the way it faces, or it points past
    /// the middle of them less than `beside` metres.
    pub fn aims_at(&self, other: &Body, round: f32, beside: f32) -> bool {
        const TOWARD: f32 = 45.0;
        let (away, yaw) = self.way(other.at);
        let off = self.off(yaw).abs();
        off < round || off < TOWARD && away * math::sin_cos_deg(off).0 < beside
    }

    /// The floor it stands on.
    pub fn at_floor(&self) -> Vec3 {
        let [x, y, z] = self.at;
        [x, y, z + sim_world::motion::SOLE_Z * UNIT]
    }
}

/// When somebody who moves with `speed` is nearer than `room` along both axes
/// to one who is `gap` away, from now until `ends`.
pub fn within(gap: [f32; 2], speed: [f32; 2], room: f32, mut ends: f32) -> Option<f32> {
    let mut begins = 0.0_f32;
    for (gap, speed) in gap.into_iter().zip(speed) {
        if speed.abs() > 0.001 {
            let (one, two) = ((gap - room) / speed, (gap + room) / speed);
            begins = begins.max(one.min(two));
            ends = ends.min(one.max(two));
        } else if gap.abs() >= room {
            return None;
        }
    }
    (room > 0.0 && begins < ends).then_some(begins)
}

/// The turn from `from` to `to` (degrees), in (-180, 180].
pub fn turn(from: f32, to: f32) -> f32 {
    sim_world::combat::ai::turn(to, from)
}

pub type Bodies = QueryState<(
    Entity,
    &'static Id,
    Option<&'static Avatar>,
    Option<&'static Object>,
    &'static Player,
    &'static Fighting,
)>;

pub type Things = QueryState<&'static Object>;

/// The doors that are shut to the people of the area now, by number.
pub fn shut(world: &World, query: &mut Things) -> BTreeSet<u32> {
    query.update_archetypes(world);
    (query.iter_manual(world))
        .filter(|object| {
            object.state.state == 0
                && (object.facts.as_deref()).is_some_and(|facts| {
                    facts.kind == ObjectKind::Door
                        && !(facts.opens_unheard() && object.state.opens(facts.opens))
                })
        })
        .map(|object| object.index)
        .collect()
}

/// Every character of the area, by number.
pub fn bodies(world: &World, query: &mut Bodies, area: &Area, now: u64) -> Vec<Body> {
    let goals = world.resource::<ModNavGoals>();
    let talk = world.resource::<ConversationHold>();
    let led = world.resource::<PartyLeader>().0;
    let held = world.resource::<SceneHeld>().world;
    query.update_archetypes(world);
    let mut bodies: Vec<Body> = query
        .iter_manual(world)
        .filter(|(_, _, avatar, object, ..)| {
            avatar.is_some() || object.is_some_and(|object| object.kind == ObjectKind::Creature)
        })
        .map(|(entity, id, avatar, object, player, fighting)| {
            let fighter = &fighting.0;
            let facts = object.and_then(|object| object.facts.as_deref());
            let mind = &fighter.mind;
            let droid = facts
                .and_then(|facts| facts.sheet.as_ref())
                .is_some_and(|sheet| sheet.race == races::DROID);
            let follows = avatar.is_none() && mind.leader.is_some() && led != Some(id.0);
            let who = match facts {
                // A droid is not built like the others.
                _ if follows && droid => Who::Other,
                _ if follows => Who::Companion,
                Some(facts) => who(area, facts),
                None => Who::Other,
            };
            let goal = goals
                .0
                .get(&id.0.0)
                .map(|entry| math::scale(entry.goal.point, UNIT));
            let goes = goal.is_some();
            let hit = fighter.last_attacker.map_or(0, |(_, when)| when);
            let acts =
                (fighter.acting).filter(|acting| acting.playing(now) && !of_life(acting.animation));
            let fidgets = acts.is_some_and(|acts| area.ignores.contains(&acts.animation))
                && !(held || talk.talks(id.0));
            let acts = acts.is_some() && !fidgets;
            let wanted = talk.talks(id.0) || fighter.target.is_some() || acts;
            let walks = (mind.moving || mind.queued) && !goes;
            // Between two of a script's walks it still has the way of the last.
            let way = (mind.walker).filter(|_| goes || mind.moving || !mind.queued);
            Body {
                entity,
                id: id.0.0,
                who,
                party: in_party(avatar, fighter),
                // The host may lead a companion instead of its own character.
                leads: led == Some(id.0)
                    || avatar.is_some_and(|avatar| avatar.0 != LEADER_SEAT || led.is_none()),
                at: math::scale(player.0.origin, UNIT),
                yaw: player.0.view[1],
                speed: [player.0.velocity[0] * UNIT, player.0.velocity[1] * UNIT],
                alive: fighter.alive(),
                floored: fighter.saber.floored(),
                armed: !fighter.weapon_away(now),
                hot: true,
                fights: fighter.combat_until > now,
                loud: fighter.shooting.fired_at.max(hit),
                strikes: fighter.saber.current_move.attack()
                    || fighter.punched_at != 0 && now < fighter.punched_at + PUNCHES,
                fired: fighter.shooting.fired_at,
                casts: fighter.force.channel.is_some(),
                talks: talk.talks(id.0),
                stuck: mind.walker.is_some_and(|walker| walker.stuck()),
                goes,
                goal,
                lost: goes && mind.walker.is_some_and(|walker| walker.waypoint.is_none()),
                ahead: way.map_or([None; 2], |walker| {
                    [walker.waypoint, walker.next].map(|to| to.map(|to| math::scale(to, UNIT)))
                }),
                taken: wanted || walks,
                strolls: walks && !wanted,
                fidgets,
            }
        })
        .collect();
    bodies.sort_unstable_by_key(|body| body.id);
    bodies
}

fn who(area: &Area, facts: &sim_world::ObjectData) -> Who {
    if facts.resident() {
        let named = |resident: &crate::area::Resident| resident.template == facts.template;
        return (area.residents.iter().position(named)).map_or(Who::Other, Who::Resident);
    }
    let tagged = |native: &crate::area::Native| native.tag.eq_ignore_ascii_case(&facts.tag);
    (area.natives.iter().position(tagged)).map_or(Who::Other, Who::Native)
}

/// Something one of them does to the world.
#[derive(Debug, Clone, Copy)]
pub enum Order {
    /// Plays a clip that began at `since`.
    Play {
        animation: u16,
        ms: u32,
        since: u64,
    },
    /// Plays nothing.
    Rest,
    Go {
        to: Vec3,
        run: bool,
    },
    Halt,
    /// Moves so many per cent slower until then (ms).
    Slowed {
        by: i16,
        until: u64,
    },
    /// Is put at a point of the floor.
    Put(Vec3),
    /// Walks straight toward a point, through what would hold it: into a
    /// seat between a table and its stool, and out of it again. `leaves` has
    /// it face the way it steps, and `anew` look for its way again from
    /// there.
    Step {
        to: Vec3,
        leaves: bool,
        anew: bool,
        runs: bool,
    },
    /// Steps back straight to a point, and faces `yaw` meanwhile.
    Back {
        to: Vec3,
        yaw: f32,
    },
    /// Goes by a point first, instead of the next corner of its way.
    Corner(Vec3),
    Face(f32),
    /// Stays at a point (`Body::at`) in this step, whatever has it walk, and
    /// faces that way.
    Hold {
        at: Vec3,
        yaw: f32,
    },
    /// Stays at a point in this step unless somebody pushes it: what it sits
    /// at or leans against is nearer than its box is wide, and would move it.
    Keep(Vec3),
    /// Is pushed (metres a second).
    Push([f32; 2]),
    Sound([u8; 16]),
    /// Begins its conversation (`Resident::talk`) with another.
    Hail {
        whom: u32,
    },
    /// Says a line of the area's remarks (`Area::remarks`) in passing.
    Say {
        line: u32,
    },
    /// Becomes an enemy of the players, or stops being one.
    Hostile(bool),
    /// Dies where it lies, of a blow by that body, and plays that clip as it
    /// does: it stays as the clip leaves it.
    Dies {
        by: u32,
        animation: u16,
    },
}

impl Order {
    /// `clip` from `since` on, a loop until something else is played. A clip
    /// played once stays on its last frame for a moment, so that what comes
    /// after blends from there.
    pub fn play(clip: &Entry, since: u64) -> Order {
        const LINGERS: u32 = 250;
        Order::Play {
            animation: clip.animation,
            ms: if clip.loops {
                u32::MAX
            } else {
                clip.ms + LINGERS
            },
            since,
        }
    }

    pub fn sound(name: &str) -> Order {
        Order::Sound(Sound::new(0, name).name)
    }
}

/// How long the way (x, y) is. `f32::hypot` differs between systems, and
/// everybody in a session must see the same.
pub fn flat(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// Where a body is (`Body::at`) that stands at `point` of the floor.
pub fn stands_at(point: Vec3) -> Vec3 {
    math::scale(walk::floor_to_origin(point), UNIT)
}

/// The floor under `point` (metres), as far as the area has one there.
pub fn floor(level: &CombatLevel, point: Vec3) -> Vec3 {
    let height = (level.nav.as_ref()).and_then(|nav| nav.height(point, FLOOR, FLOOR));
    [point[0], point[1], height.unwrap_or(point[2])]
}

/// One who walks straight on in this step (`Order::Step`), from where and
/// facing which way.
struct Step {
    entity: Entity,
    from: Vec3,
    yaw: f32,
    to: Vec3,
    leaves: bool,
    anew: bool,
    runs: bool,
    backs: bool,
}

impl Step {
    fn of(body: &Body, to: Vec3) -> Step {
        Step {
            entity: body.entity,
            from: body.at,
            yaw: body.yaw,
            to,
            leaves: false,
            anew: false,
            runs: false,
            backs: false,
        }
    }
}

#[derive(Resource, Default)]
pub struct Steps(Vec<Step>);

/// Those who stay at a point in this step: where, and which way they face
/// (`Order::Hold`), if they do not just stay there (`Order::Keep`).
#[derive(Resource, Default)]
pub struct Holds(Vec<(Entity, Vec3, Option<f32>)>);

/// Moves those of `Steps`, after everybody's own movement.
pub fn step_on(world: &mut World) {
    /// Metres a second, and the degrees a second it turns to the way, for one
    /// who walks and for one who runs.
    const PACE: [f32; 2] = [0.9, 2.4];
    /// Metres a second for one who steps back.
    const BACKS: f32 = 0.75;
    const TURNS: [f32; 2] = [140.0, 280.0];
    /// How far round (degrees) a way is to its side.
    const ASIDE: f32 = 75.0;
    /// Shorter than this (metres) a step needs no turn, for one who arrives
    /// and for one who leaves.
    const SHORT: [f32; 2] = [0.3, 0.05];
    /// How much higher (metres) the floor may be after one step.
    const RISES: f32 = 0.02;
    /// Who is faster than this (metres a second) has been pushed.
    const PUSHED: f32 = 0.3;
    let holds = world
        .get_resource_mut::<Holds>()
        .map(|mut holds| std::mem::take(&mut holds.0));
    for (entity, at, yaw) in holds.unwrap_or(Vec::new()) {
        if let Some(mut player) = world.get_mut::<Player>(entity) {
            let [x, y, z] = math::scale(at, 1.0 / UNIT);
            let motion = &mut player.0;
            let [vx, vy, _] = motion.velocity;
            if yaw.is_none() && flat(vx, vy) * UNIT > PUSHED {
                continue;
            }
            // What it sits at lifts a body out and up: that is undone too.
            motion.origin = [x, y, motion.origin[2].min(z)];
            motion.velocity = [0.0; 3];
            if let Some(yaw) = yaw {
                motion.face(yaw);
                // The legs of one whom a script has walk on stand as well.
                for part in [&mut motion.legs, &mut motion.torso] {
                    if matches!(part.anim, Anim::BOTH_WALK1 | Anim::BOTH_RUN1) {
                        part.anim = Anim::BOTH_STAND1;
                    }
                }
            }
        }
    }
    let steps = world
        .get_resource_mut::<Steps>()
        .map(|mut steps| std::mem::take(&mut steps.0));
    let seconds = world.resource::<Clock>().msec as f32 / 1000.0;
    for step in steps.unwrap_or(Vec::new()) {
        let Step {
            entity, from, to, ..
        } = step;
        // The way it found from where it was is not the way from there. One
        // who found none looks again in every step (`Body::lost`).
        if let Some(mut fighting) = world.get_mut::<Fighting>(entity) {
            let walker = &mut fighting.0.mind.walker;
            *walker = walker.filter(|walker| !step.anew || walker.waypoint.is_none());
        }
        let Some(mut player) = world.get_mut::<Player>(entity) else {
            continue;
        };
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let left = flat(dx, dy);
        // Slowly while it turns to the way, and not at all while that is to
        // its side: it would walk sideways.
        let off = match !step.backs && left > SHORT[usize::from(step.leaves)] {
            true => turn(step.yaw, math::atan2_deg(dy, dx)),
            false => 0.0,
        };
        let gait = usize::from(step.runs);
        let pace = if step.backs { BACKS } else { PACE[gait] };
        let pace = pace * (1.0 - off.abs() / ASIDE).max(0.0);
        let gone = (pace * seconds / left.max(0.001)).min(1.0);
        // The step that gets there ends the walk.
        let pace = match gone < 1.0 {
            true => pace / left.max(0.001) / UNIT,
            false => 0.0,
        };
        let motion = &mut player.0;
        motion.origin[0] = (from[0] + dx * gone) / UNIT;
        motion.origin[1] = (from[1] + dy * gone) / UNIT;
        // A thing it stands in would lift it.
        motion.origin[2] = motion.origin[2].min((from[2] + RISES) / UNIT);
        motion.velocity = [dx * pace, dy * pace, 0.0];
        // Its walker has turned one who leaves or steps back to another way.
        if off != 0.0 || step.leaves || step.backs {
            let most = TURNS[gait] * seconds;
            motion.face(step.yaw + off.clamp(-most, most));
        }
        if gone < 1.0 {
            let anim = match step.backs {
                true => Anim::BOTH_WALKBACK1,
                false => [Anim::BOTH_WALK1, Anim::BOTH_RUN1][gait],
            };
            motion.legs.anim = anim;
            motion.torso.anim = anim;
        }
    }
}

/// Carries out `orders`, in the order they were given.
pub fn carry_out(world: &mut World, area: &Area, bodies: &[Body], orders: Vec<(usize, Order)>) {
    for (who, order) in orders {
        carry_out_one(world, area, &bodies[who], order);
    }
}

fn carry_out_one(world: &mut World, area: &Area, body: &Body, order: Order) {
    let id = SimId(body.id);
    let now = world.resource::<Clock>().time_ms;
    match order {
        Order::Go { to, run } => {
            let entry = NavGoalEntry {
                goal: Goal {
                    point: walk::floor_to_origin(to),
                    range: ARRIVES / UNIT,
                    run,
                },
                target: None,
                face_target: false,
                owner_mod: LIVING_GOALS,
            };
            world.resource_mut::<ModNavGoals>().0.insert(id.0, entry);
        }
        Order::Halt => {
            let goals = &mut world.resource_mut::<ModNavGoals>().0;
            let own = |goal: &NavGoalEntry| goal.owner_mod == LIVING_GOALS;
            if goals.get(&id.0).is_some_and(own) {
                goals.remove(&id.0);
            }
            // What others have it do goes on.
            if !goals.contains_key(&id.0)
                && let Some(mut fighting) = world.get_mut::<Fighting>(body.entity)
            {
                fighting.0.mind.walker = None;
            }
        }
        Order::Sound(name) => {
            let sound = Notice::Sound(Sound { object: id.0, name });
            let seats = world.resource::<SeatsHeld>().0;
            let told = (0..seats).map(|seat| (Seat(seat), sound.clone()));
            world.resource_mut::<Notices>().0.extend(told);
        }
        Order::Play {
            animation,
            ms,
            since,
        } => {
            if let Some(mut fighting) = world.get_mut::<Fighting>(body.entity) {
                fighting.0.acting = Some(Acting {
                    animation,
                    since,
                    ms,
                    origin: ActingOrigin::Script,
                });
            }
        }
        Order::Rest => {
            if let Some(mut fighting) = world.get_mut::<Fighting>(body.entity)
                && (fighting.0.acting)
                    .is_some_and(|acting| body.fidgets || of_life(acting.animation))
            {
                fighting.0.acting = None;
            }
        }
        Order::Put(at) => {
            if let Some(mut player) = world.get_mut::<Player>(body.entity) {
                player.0.origin = walk::floor_to_origin(at);
                player.0.velocity = [0.0; 3];
            }
        }
        Order::Step {
            to,
            leaves,
            anew,
            runs,
        } => {
            let mut steps = world.get_resource_or_init::<Steps>();
            steps.0.push(Step {
                leaves,
                anew,
                runs,
                ..Step::of(body, to)
            });
        }
        Order::Back { to, yaw } => {
            let mut steps = world.get_resource_or_init::<Steps>();
            steps.0.push(Step {
                yaw,
                anew: true,
                backs: true,
                ..Step::of(body, to)
            });
        }
        Order::Corner([x, y, _]) => {
            let goal = (world.resource::<ModNavGoals>().0.get(&id.0)).map(|entry| entry.goal.point);
            let Some(mut fighting) = world.get_mut::<Fighting>(body.entity) else {
                return;
            };
            let mind = &mut fighting.0.mind;
            // One who sets out has no walker yet, and would take a step on
            // a way without the point.
            if let Some(goal) = goal.filter(|_| mind.walker.is_none()) {
                mind.walk_to(goal, 0.0).since_ms = now;
            }
            if let Some(walker) = &mut mind.walker {
                let [_, _, z] = walker.waypoint.unwrap_or(math::scale(body.at, 1.0 / UNIT));
                let corner = Some([x / UNIT, y / UNIT, z]);
                if walker.waypoint != corner {
                    walker.waypoint = corner;
                    walker.next = None;
                    walker.rounding = true;
                    walker.best = f32::MAX;
                }
            }
        }
        Order::Hold { at, yaw } => {
            let mut holds = world.get_resource_or_init::<Holds>();
            holds.0.push((body.entity, at, Some(yaw)));
        }
        Order::Keep([x, y, _]) => {
            let mut holds = world.get_resource_or_init::<Holds>();
            holds.0.push((body.entity, [x, y, body.at[2]], None));
            // The last step of a walk that has just ended is none any more.
            if let Some(mut player) = world.get_mut::<Player>(body.entity) {
                player.0.velocity = [0.0; 3];
            }
        }
        Order::Face(yaw) => {
            if let Some(mut player) = world.get_mut::<Player>(body.entity) {
                player.0.face(yaw);
            }
        }
        Order::Hail { whom } => {
            if let Who::Resident(at) = body.who {
                world.get_resource_or_init::<Parley>().hails.push(Hail {
                    by: id,
                    whom: SimId(whom),
                    dialog: area.residents[at].talk.clone(),
                });
            }
        }
        Order::Say { line } => {
            world.get_resource_or_init::<Parley>().says.push(Say {
                by: id,
                dialog: area.remarks.clone(),
                entry: line,
            });
        }
        Order::Slowed { by, until } => {
            let slowed = Lasting {
                modifies: Modifies::Speed,
                amount: -by,
                until,
                ..Lasting::BLANK
            };
            if let Some(mut fighting) = world.get_mut::<Fighting>(body.entity) {
                fighting.0.effects.add(slowed, now);
            }
        }
        Order::Hostile(on) => {
            if let Some(mut fighting) = world.get_mut::<Fighting>(body.entity) {
                fighting.0.faction = on.then_some(factions::HOSTILE_1);
            }
        }
        Order::Dies { by, animation } => {
            if let Some(mut fighting) = world.get_mut::<Fighting>(body.entity) {
                let fighter = &mut fighting.0;
                fighter.hp = 0;
                fighter.life = Life::Dead;
                fighter.fallen = None;
                fighter.last_attacker = Some((SimId(by), now));
                fighter.acting = Some(Acting {
                    animation,
                    since: now,
                    ms: DIES_IN,
                    origin: ActingOrigin::Script,
                });
            }
            if let Some(mut player) = world.get_mut::<Player>(body.entity) {
                player.0 = MotionState::dead(player.0.origin, body.yaw);
            }
        }
        Order::Push([x, y]) => {
            if let Some(mut player) = world.get_mut::<Player>(body.entity) {
                player.0.velocity[0] += x / UNIT;
                player.0.velocity[1] += y / UNIT;
            }
        }
    }
}
