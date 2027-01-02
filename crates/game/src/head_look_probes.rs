//! The head's look (`head_look`; `kjk sim probes --only "head look"`). On
//! heads made here: a listener 90° to the side turns its head no further
//! than its arc (`head_arc_h`), and not at all with an arc of none; a tall
//! speaker looking at a short listener 1.5 m off pitches its head down
//! within `head_arc_v`; a speaker's change brings the head onto the new one
//! in under `SWITCH_S`, no frame turning it faster than the look's speed;
//! a hung head's neck takes its share of the turn and the face still ends
//! on its target; a head with nothing to look at is left as the level hold
//! sets it. A party member's glance never starts through a wall, never at
//! a player in stealth, lets go after `GLANCE_S` and does not start again
//! while it rests. In a conversation with a `StuntList`, only a line that
//! poses a body on a stunt clip stops its talking animation and its head's
//! look (`stunt_lines`). On the games' heads: how many have eyeballs of their own
//! to turn (none: the eyes stay in the head), and a look split with the neck
//! keeps the neck's ring on the collar (`recoil`'s measure).

use asset_odyssey::hooks;
use asset_odyssey::model::{ModelIr, NodeIr};
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use sim::SimId;

use crate::head_look::{
    CLOSE_GLANCE_M, GLANCE_M, GLANCE_REST_S, GLANCE_S, GLANCE_TURN_DEG_S, Gaze, Glance, Head,
    HeadBone, Hold, Hung, TALK_TURN_DEG_S, gaze_angles, head_bone,
};
use crate::probe_kit::{Checks, check, not_installed};

/// How long (seconds) a speaker's change may take to bring the head within
/// `ON_TARGET_DEG` of the new speaker.
const SWITCH_S: f32 = 0.5;
/// How near (degrees) a head's face comes to what it looks at.
const ON_TARGET_DEG: f32 = 1.0;
/// A frame (ms).
const FRAME_MS: f64 = 16.0;
/// How many vertices an eye's node carries the most of for it to be an
/// eyeball of its own (a sphere's fewest is more).
const EYEBALL_VERTICES: usize = 8;

pub fn probes() -> Checks {
    let mut checks = vec![
        ("head turns within its arc", arcs()),
        ("head pitches down to a short listener", pitch()),
        ("head pitches down to a lowered head", lowered_gaze()),
        ("head follows a speaker's change", switch()),
        (
            "diagonal head turn stays within speed limit",
            diagonal_speed(),
        ),
        ("hung head's neck shares the turn", neck_share()),
        ("head with nothing to look at", no_look()),
        ("a ragdoll's head is let go at once", limp()),
        ("glance never through a wall", glance_wall()),
        ("glance never at a player in stealth", glance_stealth()),
        ("glance never at a hidden player", glance_hidden()),
        ("glance stops when companion is busy", glance_conditions()),
        (
            "npc glance triggers only at close range",
            npc_glance_range(),
        ),
        ("glance lets go and rests", glance_rests()),
        (
            "blended clip on unkeyed head bone does not compound",
            blended_clip_does_not_compound(),
        ),
        (
            "a stunt list stops talking only on its posed lines",
            stunt_lines(),
        ),
        ("heads' eyes", eyes()),
    ];
    checks.extend(crate::recoil::look_seams());
    checks
}

/// A conversation of two creatures whose `StuntList` names only its owner
/// (as Kreia's `101kreia` does), without `AnimatedCut`. On a line that names
/// no cutscene clip, whoever speaks plays the talking animation and both
/// heads turn. On a line that poses the owner on a stunt clip, by the
/// camera's clip or by the line's own `AnimList`, the owner does neither and
/// the other creature still does. An animated cut stops both for everyone.
fn stunt_lines() -> Result<String, String> {
    use fmt_odyssey::gff::{GffField, GffStruct, GffValue};
    use sim::module::{Body, ObjectData, ObjectKind, Placement};
    use sim::script::dialogue::Conversation;

    const CUT_CLIP: u16 = 1201;
    let record = |fields: Vec<(&str, GffValue)>| GffStruct {
        id: 0,
        fields: (fields.into_iter())
            .map(|(name, value)| GffField {
                label: name.as_bytes().to_vec(),
                value,
            })
            .collect(),
    };
    let line = |camera: u16, own: u16| {
        let anim = record(vec![
            ("Participant", GffValue::String(Vec::new())),
            ("Animation", GffValue::Word(own)),
        ]);
        record(vec![
            ("CameraAnimation", GffValue::Word(camera)),
            ("AnimList", GffValue::List(vec![anim])),
        ])
    };
    let talk = |animated_cut: u8| {
        let stunt = record(vec![
            ("Participant", GffValue::String(Vec::new())),
            ("StuntModel", GffValue::ResRef(b"stunt".to_vec())),
        ]);
        let entries = vec![line(0, 0), line(CUT_CLIP, 0), line(0, CUT_CLIP)];
        fmt_odyssey::dlg::Dlg::read(&record(vec![
            ("AnimatedCut", GffValue::Byte(animated_cut)),
            ("StuntList", GffValue::List(vec![stunt])),
            ("EntryList", GffValue::List(entries)),
        ]))
    };
    let ground = sim::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("no module")?).clone();
    let entry = data.entry.position;
    for (tag, x) in [("owner_body", 1.0), ("other_body", 2.5)] {
        data.placements.push(Placement::Own(ObjectData {
            body: Some(Body {
                appearance: 6,
                size: 3,
                movement: 0,
                walk_mps: 1.7,
                run_mps: 5.4,
                head_arc_h: 35.0,
                bag: 0,
                destroy_ms: 0,
                fade_ms: None,
                bulk: None,
            }),
            ..ObjectData::bare(
                ObjectKind::Creature,
                tag,
                [entry[0] + x, entry[1] + 3.0, entry[2]],
            )
        }));
    }
    let library = sim::probe::library_of(Vec::new(), Default::default())
        .with_dialogue("listed", talk(0))
        .with_dialogue("cut", talk(1));
    let level = ground.with_module(data).with_scripts(library);
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level.clone())
        .map_err(|error| error.to_string())?;
    let mut snapshot = world.snapshot();
    let objects = sim::Instances::in_snapshot(&level, &snapshot);
    let body = |tag: &str| crate::cast::tagged(&snapshot, &objects, tag).ok_or("a body is missing");
    let (owner, other) = (body("owner_body")?, body("other_body")?);
    let object = |id: SimId| script_ncs::vm::ObjectId(id.0);

    let both = vec![owner, other];
    let cases = [
        ("ordinary line", "listed", 0, owner, true, both.clone()),
        (
            "camera clip, owner speaks",
            "listed",
            1,
            owner,
            false,
            vec![other],
        ),
        (
            "camera clip, other speaks",
            "listed",
            1,
            other,
            true,
            vec![other],
        ),
        (
            "own clip, owner speaks",
            "listed",
            2,
            owner,
            false,
            vec![other],
        ),
        (
            "own clip, other speaks",
            "listed",
            2,
            other,
            true,
            vec![other],
        ),
        ("animated cut", "cut", 0, owner, false, Vec::new()),
    ];
    let mut wrong = Vec::new();
    for (name, dialog, entry, speaker, talks, turns) in &cases {
        let listener = if *speaker == owner { other } else { owner };
        snapshot.talk.conversations = vec![Conversation {
            id: 1,
            dialog: dialog.to_string(),
            owner: object(owner),
            entry: *entry,
            speaker: object(*speaker),
            listener_now: object(listener),
            ..Default::default()
        }];
        let speakers = crate::cast::speakers(&snapshot, &level);
        let talking = speakers.iter().any(|(_, who)| who == speaker);
        let mut turned: Vec<SimId> = (crate::head_look::looks(&snapshot, &level).iter())
            .map(|(who, ..)| *who)
            .collect();
        turned.sort();
        let mut turns = turns.clone();
        turns.sort();
        if talking != *talks || turned != turns {
            wrong.push(format!(
                "{name}: talking {talking}, heads {turned:?}, expected {talks} and {turns:?}"
            ));
        }
    }
    check(
        wrong.is_empty(),
        if wrong.is_empty() {
            format!("{} lines", cases.len())
        } else {
            wrong.join("; ")
        },
    )
}

/// A body made here: its spine and, with `hung`, a head model hung at its
/// `headhook` (a lower neck, a neck, a turning node and a face), else a head
/// of its own (`head_g`). Its nodes in a world of their own, at rest, and
/// its head bone.
struct Made {
    world: World,
    bone: HeadBone,
    neck: Option<Entity>,
    /// Every entity's transform at rest: what each frame's pose puts back.
    rest: Vec<(Entity, Transform)>,
}

impl Made {
    fn new(hung: bool) -> Made {
        let node = |name: &str, parent: usize, z: f32, root: &NodeIr| NodeIr {
            name: name.into(),
            parent: Some(parent),
            translation: [0.0, 0.0, z],
            ..root.clone()
        };
        let mut body = crate::course::model_of("body", Vec::new());
        let root = body.nodes[0].clone();
        body.nodes.push(node(hooks::TORSO, 0, 1.0, &root));
        body.nodes.push(node(hooks::UPPER_TORSO, 1, 0.3, &root));
        if !hung {
            body.nodes.push(node(hooks::HEAD, 2, 0.3, &root));
        } else {
            body.nodes.push(node(hooks::HEAD_HOOK, 2, 0.25, &root));
        }
        let mut world = World::new();
        let spawn = |world: &mut World, ir: &ModelIr| -> Vec<Entity> {
            (ir.nodes.iter())
                .map(|n| {
                    world
                        .spawn(Transform::from_translation(Vec3::from_array(n.translation)))
                        .id()
                })
                .collect()
        };
        let nodes = spawn(&mut world, &body);
        let (bone, neck) = if hung {
            let mut head = crate::course::model_of("head", Vec::new());
            let root = head.nodes[0].clone();
            head.nodes.push(node("necklwr_g", 0, 0.0, &root));
            head.nodes.push(node("neck_g", 1, 0.05, &root));
            head.nodes.push(node("hturn_g", 2, 0.06, &root));
            head.nodes.push(node(hooks::HEAD, 3, 0.04, &root));
            let head_nodes = spawn(&mut world, &head);
            let hung = Hung {
                ir: &head,
                nodes: &head_nodes,
                hook: 3,
                root: (head_nodes[0], Quat::IDENTITY),
            };
            (head_bone((&body, &nodes), Some(hung)), Some(head_nodes[2]))
        } else {
            (head_bone((&body, &nodes), None), None)
        };
        let mut query = world.query::<(Entity, &Transform)>();
        let rest = query.iter(&world).map(|(e, t)| (e, *t)).collect();
        Made {
            world,
            bone: bone.expect("a head bone made here"),
            neck,
            rest,
        }
    }

    /// One frame at `ms`: the pose put back at rest, then the head turned
    /// toward `gaze`.
    fn frame(&mut self, head: &mut Head, gaze: Option<Gaze>, ms: f64) {
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut self.world);
        let mut transforms = state.get_mut(&mut self.world).expect("transforms");
        for &(entity, at) in &self.rest {
            if let Ok(mut t) = transforms.get_mut(entity) {
                *t = at;
            }
        }
        let hold = Hold {
            heading: None,
            share: 1.0,
            alive: true,
            down: false,
            crouched: false,
            armed: false,
        };
        head.turn(
            (gaze, Vec3::Y, ms),
            (Some(hold), None, None),
            &self.bone,
            &mut transforms,
        );
    }

    /// One frame at `ms` of a body that falls as a ragdoll: the pose put
    /// back at rest, then the head let go (`Head::go_limp`).
    fn limp_frame(&mut self, head: &mut Head, ms: f64) {
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut self.world);
        let mut transforms = state.get_mut(&mut self.world).expect("transforms");
        for &(entity, at) in &self.rest {
            if let Ok(mut t) = transforms.get_mut(entity) {
                *t = at;
            }
        }
        head.go_limp(&self.bone, ms, &mut transforms);
    }

    /// The head's place and the way its face looks (the model's space).
    fn facing(&mut self) -> (Vec3, Vec3) {
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut self.world);
        let transforms = state.get_mut(&mut self.world).expect("transforms");
        self.bone
            .facing(&transforms)
            .unwrap_or((Vec3::ZERO, Vec3::Y))
    }
}

/// How far (degrees) the face, as it stands, is from looking at `at`.
fn off_target(made: &mut Made, at: Vec3) -> f32 {
    let (head, face) = made.facing();
    face.angle_between(at - head).to_degrees()
}

/// Turns the head toward `gaze` for `seconds`, from `from` ms: the last
/// frame's ms.
fn settle(
    made: &mut Made,
    head: &mut Head,
    gaze: Option<Gaze>,
    (from, seconds): (f64, f64),
) -> f64 {
    let mut ms = from;
    while ms < from + seconds * 1000.0 {
        made.frame(head, gaze, ms);
        ms += FRAME_MS;
    }
    ms
}

/// A head that hangs on its body looks 60° to the left for 2 seconds. On
/// the first frame its body falls as a ragdoll, the head is let go: its
/// face looks straight ahead as the pose has it, with nothing of the look
/// left. Half a second later it still does. When the body is up and the
/// head looks at the same point again, it starts from straight ahead: after
/// one frame it has turned less than 5°. A look or another turn that stayed
/// on a ragdoll would put the head of a knocked-down enemy out of line with
/// its body.
fn limp() -> Result<String, String> {
    let mut made = Made::new(true);
    let mut head = Head::default();
    let (eyes, _) = made.facing();
    let gaze = Gaze {
        at: eyes + Vec3::NEG_X * 1.5,
        arc: (60.0, 25.0),
        speed: TALK_TURN_DEG_S,
    };
    let turned = |made: &mut Made| {
        let (_, face) = made.facing();
        Vec3::Y.angle_between(face.with_z(0.0)).to_degrees()
    };
    let ms = settle(&mut made, &mut head, Some(gaze), (0.0, 2.0));
    let looking = turned(&mut made);
    made.limp_frame(&mut head, ms);
    let at_once = turned(&mut made);
    let mut now = ms;
    while now < ms + 500.0 {
        now += FRAME_MS;
        made.limp_frame(&mut head, now);
    }
    let later = turned(&mut made);
    made.frame(&mut head, Some(gaze), now + FRAME_MS);
    let again = turned(&mut made);
    check(
        looking > 55.0 && at_once < 0.5 && later < 0.5 && again < 5.0,
        format!(
            "the face stands off straight ahead: looking {looking:.1}°, on the first limp frame \
             {at_once:.2}°, half a second later {later:.2}°, one frame into looking again \
             {again:.2}°"
        ),
    )
}

fn arcs() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut ok = true;
    for arc in [60.0f32, 30.0, 0.0] {
        let mut made = Made::new(false);
        let mut head = Head::default();
        let (eyes, _) = made.facing();
        // 90° to the left, level with the eyes.
        let gaze = Gaze {
            at: eyes + Vec3::NEG_X * 1.5,
            arc: (arc, 25.0),
            speed: TALK_TURN_DEG_S,
        };
        settle(&mut made, &mut head, Some(gaze), (0.0, 2.0));
        let (_, face) = made.facing();
        let turned = Vec3::Y.angle_between(face.with_z(0.0)).to_degrees();
        ok &= (turned - arc).abs() <= ON_TARGET_DEG;
        lines.push(format!("arc {arc}°: turned {turned:.1}°"));
    }
    check(ok, lines.join("; "))
}

fn pitch() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut ok = true;
    // 0.8 m down at 1.5 m: 28°, past an arc of 25°; 0.4 m down: 15°.
    for (down, arc, wanted) in [(0.8f32, 25.0f32, -25.0f32), (0.4, 25.0, -14.93)] {
        let mut made = Made::new(false);
        let mut head = Head::default();
        let (eyes, _) = made.facing();
        let gaze = Gaze {
            at: eyes + Vec3::new(0.0, 1.5, -down),
            arc: (60.0, arc),
            speed: TALK_TURN_DEG_S,
        };
        let angles = gaze_angles(eyes, Vec3::Y, &gaze);
        settle(&mut made, &mut head, Some(gaze), (0.0, 2.0));
        let (_, face) = made.facing();
        let pitched = face.z.asin().to_degrees();
        ok &= (pitched - wanted).abs() <= ON_TARGET_DEG && angles.1 >= -arc;
        lines.push(format!(
            "{down} m down: pitched {pitched:.1}° (wanted {wanted:.1}°)"
        ));
    }
    check(ok, lines.join("; "))
}

fn lowered_gaze() -> Result<String, String> {
    let mut made = Made::new(false);
    let mut head = Head::default();
    let (eyes, _) = made.facing();
    let drop = eyes.z - 0.95;
    let wanted = (-drop).atan2(1.5).to_degrees();
    let gaze = Gaze {
        at: eyes + Vec3::new(0.0, 1.5, -drop),
        arc: (60.0, 25.0),
        speed: TALK_TURN_DEG_S,
    };
    settle(&mut made, &mut head, Some(gaze), (0.0, 2.0));
    let (_, face) = made.facing();
    let pitched = face.z.asin().to_degrees();
    check(
        (pitched - wanted).abs() <= ON_TARGET_DEG && pitched < -20.0,
        format!("lowered target {drop:.2} m down: pitched {pitched:.1}° (wanted {wanted:.1}°)"),
    )
}

fn switch() -> Result<String, String> {
    let mut made = Made::new(false);
    let mut head = Head::default();
    let (eyes, _) = made.facing();
    let at = |yaw: f32| eyes + Quat::from_rotation_z(yaw.to_radians()) * Vec3::Y * 1.5;
    let gaze = |yaw: f32| Gaze {
        at: at(yaw),
        arc: (60.0, 25.0),
        speed: TALK_TURN_DEG_S,
    };
    let ms = settle(&mut made, &mut head, Some(gaze(30.0)), (0.0, 1.5));
    let (mut reached, mut fastest, mut last) = (None, 0.0f32, made.facing().1);
    for frame in 0..90 {
        let now = ms + f64::from(frame) * FRAME_MS;
        made.frame(&mut head, Some(gaze(-30.0)), now);
        let (_, face) = made.facing();
        fastest = fastest.max(face.angle_between(last).to_degrees() / (FRAME_MS as f32 / 1000.0));
        last = face;
        if reached.is_none() && off_target(&mut made, at(-30.0)) <= ON_TARGET_DEG {
            reached = Some((frame + 1) as f32 * FRAME_MS as f32 / 1000.0);
        }
    }
    check(
        reached.is_some_and(|s| s < SWITCH_S) && fastest <= TALK_TURN_DEG_S * 1.01,
        format!("60° across in {reached:?} s, at most {fastest:.0}°/s"),
    )
}

fn diagonal_speed() -> Result<String, String> {
    let mut made = Made::new(false);
    let mut head = Head::default();
    let (eyes, _) = made.facing();
    let target = |yaw: f32, pitch: f32| {
        let turned = Quat::from_rotation_z(yaw.to_radians());
        let side = (turned * Vec3::Y).cross(Vec3::Z).normalize();
        eyes + Quat::from_axis_angle(side, pitch.to_radians()) * turned * Vec3::Y * 1.5
    };
    let gaze = |yaw: f32, pitch: f32| Gaze {
        at: target(yaw, pitch),
        arc: (60.0, 25.0),
        speed: TALK_TURN_DEG_S,
    };
    let ms = settle(&mut made, &mut head, Some(gaze(-45.0, -20.0)), (0.0, 1.5));
    let (mut last_yaw, mut last_pitch) = (head.yaw, head.pitch);
    let (mut fastest, mut reached) = (0.0f32, None);
    let dt = FRAME_MS as f32 / 1000.0;
    for frame in 0..90 {
        let now = ms + f64::from(frame) * FRAME_MS;
        made.frame(&mut head, Some(gaze(45.0, 20.0)), now);
        fastest = fastest.max((head.yaw - last_yaw).hypot(head.pitch - last_pitch) / dt);
        (last_yaw, last_pitch) = (head.yaw, head.pitch);
        if reached.is_none() && off_target(&mut made, target(45.0, 20.0)) <= ON_TARGET_DEG {
            reached = Some((frame + 1) as f32 * dt);
        }
    }
    check(
        reached.is_some() && fastest <= TALK_TURN_DEG_S + 1.0,
        format!("diagonal reached in {reached:?} s, at most {fastest:.1}°/s"),
    )
}

fn neck_share() -> Result<String, String> {
    let mut made = Made::new(true);
    let mut head = Head::default();
    let (eyes, _) = made.facing();
    let at = eyes + Vec3::new(-0.8, 1.2, -0.4);
    let gaze = Gaze {
        at,
        arc: (60.0, 25.0),
        speed: TALK_TURN_DEG_S,
    };
    settle(&mut made, &mut head, Some(gaze), (0.0, 2.0));
    let off = off_target(&mut made, at);
    let necked = made
        .neck
        .and_then(|neck| made.world.get::<Transform>(neck))
        .map_or(0.0, |t| {
            t.rotation.angle_between(Quat::IDENTITY).to_degrees()
        });
    check(
        off <= ON_TARGET_DEG && necked > 1.0,
        format!("the face {off:.2}° off its target, the neck turned {necked:.1}°"),
    )
}

fn no_look() -> Result<String, String> {
    let mut made = Made::new(false);
    let mut head = Head::default();
    settle(&mut made, &mut head, None, (0.0, 1.0));
    let (_, face) = made.facing();
    let off = face.angle_between(Vec3::Y).to_degrees();
    check(
        off < 0.01 && head.yaw.abs() < 1e-4 && head.pitch.abs() < 1e-4,
        format!("the face {off:.4}° from ahead"),
    )
}

/// A party member at the origin facing +Y, a player 2 m before it.
fn glance_scene() -> ((Vec3, f32), Vec<(SimId, Vec3)>) {
    let eyes = Vec3::new(0.0, 0.0, 1.6);
    ((eyes, 90.0), vec![(SimId(7), eyes + Vec3::Y * 2.0)])
}

fn glance_wall() -> Result<String, String> {
    let (me, players) = glance_scene();
    let mut glance = Glance::default();
    let started = (0..400)
        .filter_map(|frame| {
            glance.follow(
                f64::from(frame) * FRAME_MS,
                true,
                GLANCE_M,
                me,
                &players,
                &mut |_, _| false,
            )
        })
        .count();
    let mut open = Glance::default();
    let seen = open
        .follow(0.0, true, GLANCE_M, me, &players, &mut |_, _| true)
        .is_some();
    check(
        started == 0 && seen,
        format!("{started} frames glanced through a wall; in the open: {seen}"),
    )
}

fn glance_stealth() -> Result<String, String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|error| error.to_string())?;
    let mut snapshot = world.snapshot().clone();
    let seen = crate::head_look::players(&snapshot, |_| Some(Vec3::Z)).len();
    let body = snapshot.body(sim::Seat(0)).ok_or("no body")?.id;
    for entity in &mut snapshot.entities {
        if entity.id == body
            && let Some(fighter) = &mut entity.fighter
        {
            fighter.covert.stealth = true;
        }
    }
    let hidden = crate::head_look::players(&snapshot, |_| Some(Vec3::Z)).len();
    check(
        seen == 1 && hidden == 0,
        format!("{seen} player to glance at in the open, {hidden} in stealth"),
    )
}

fn glance_hidden() -> Result<String, String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|error| error.to_string())?;
    let mut snapshot = world.snapshot().clone();
    let seen = crate::head_look::players(&snapshot, |_| Some(Vec3::Z)).len();
    let body = snapshot.body(sim::Seat(0)).ok_or("no body")?.id;
    for entity in &mut snapshot.entities {
        if entity.id == body
            && let Some(fighter) = &mut entity.fighter
        {
            fighter.hidden = true;
        }
    }
    let hidden = crate::head_look::players(&snapshot, |_| Some(Vec3::Z)).len();
    check(
        seen == 1 && hidden == 0,
        format!("{seen} player to glance at when shown, {hidden} when hidden"),
    )
}

fn glance_conditions() -> Result<String, String> {
    let (me, players) = glance_scene();
    let mut glance = Glance::default();
    let started = glance
        .follow(0.0, true, GLANCE_M, me, &players, &mut |_, _| true)
        .is_some();
    let blocked = glance
        .follow(FRAME_MS, false, GLANCE_M, me, &players, &mut |_, _| true)
        .is_none();
    let rested = glance
        .follow(FRAME_MS * 2.0, true, GLANCE_M, me, &players, &mut |_, _| {
            true
        })
        .is_none();
    check(
        started && blocked && rested,
        format!("started={started}, blocked_when_busy={blocked}, resting_after={rested}"),
    )
}

fn npc_glance_range() -> Result<String, String> {
    let eyes = Vec3::new(0.0, 0.0, 1.6);
    let me = (eyes, 90.0);
    let mid = [(SimId(7), eyes + Vec3::Y * 2.5)];
    let close = [(SimId(7), eyes + Vec3::Y * 1.2)];
    let mut npc = Glance::default();
    let mid_npc = npc
        .follow(0.0, true, CLOSE_GLANCE_M, me, &mid, &mut |_, _| true)
        .is_some();
    let mut party = Glance::default();
    let mid_party = party
        .follow(0.0, true, GLANCE_M, me, &mid, &mut |_, _| true)
        .is_some();
    let close_npc = npc
        .follow(FRAME_MS, true, CLOSE_GLANCE_M, me, &close, &mut |_, _| true)
        .is_some();
    check(
        !mid_npc && mid_party && close_npc,
        format!("2.5m npc={mid_npc}, 2.5m party={mid_party}, 1.2m npc={close_npc}"),
    )
}

fn glance_rests() -> Result<String, String> {
    let (me, players) = glance_scene();
    let mut glance = Glance::default();
    let mut on = Vec::new();
    let mut ms = 0.0;
    while ms < (GLANCE_S + GLANCE_REST_S + 1.0) * 1000.0 {
        on.push((
            ms,
            glance
                .follow(ms, true, GLANCE_M, me, &players, &mut |_, _| true)
                .is_some(),
        ));
        ms += FRAME_MS;
    }
    let held = on
        .iter()
        .take_while(|(_, on)| *on)
        .last()
        .map_or(0.0, |(ms, _)| *ms / 1000.0);
    let again = on
        .iter()
        .skip_while(|(_, on)| *on)
        .find(|(_, on)| *on)
        .map(|(ms, _)| *ms / 1000.0);
    check(
        (held - GLANCE_S).abs() < 0.05
            && again.is_some_and(|again| again >= GLANCE_S + GLANCE_REST_S - 0.05),
        format!(
            "held {held:.2} s, glanced again at {again:?} s (rests {GLANCE_REST_S} s; turns at {GLANCE_TURN_DEG_S}°/s)"
        ),
    )
}

/// The heads looked at for eyeballs of their own: K1's and TSL's player
/// heads, men's and women's, and a companion's.
const HEADS: [(&str, &str); 8] = [
    ("k1", "pmha01"),
    ("k1", "pmhc01"),
    ("k1", "pfha01"),
    ("k1", "pfhc01"),
    ("k1", "p_carthh"),
    ("tsl", "pmhb01"),
    ("tsl", "pfhb01"),
    ("tsl", "p_kreiah"),
];

/// Each head's nodes named for an eye (`eye` in the name: `eyela`, `eyera`,
/// and the lower lids' `f_llweye_g`, `f_rlweye_g`), and how many of its
/// mesh's vertices each carries the most of. An eyeball would be a mesh of
/// its own on its node (`EYEBALL_VERTICES` and more); the games' human heads
/// have none: `eyela` and `eyera` carry no vertex, the lids a few of the
/// face's. Their eyes are painted on the face and turn with the head, so the
/// look turns no eyes of their own.
fn eyes() -> Result<String, String> {
    let discovery = crate::discover();
    let mut found = Vec::new();
    let mut looked = 0;
    let mut eyeballs = 0;
    for (game, name) in HEADS {
        let Ok(scene) = crate::viewer::load_model(&discovery, game, name, None) else {
            continue;
        };
        let Some(ir) = scene.models.first().map(|placed| &placed.ir) else {
            continue;
        };
        looked += 1;
        let named: Vec<usize> = (ir.nodes.iter().enumerate())
            .filter(|(_, n)| {
                let name = n.name.to_ascii_lowercase();
                name.contains("eye") && !name.contains("lid") && !name.contains("brow")
            })
            .map(|(at, _)| at)
            .collect();
        // How many vertices each eye node carries the most of: an eyeball
        // is a mesh of its own on its node; a lid's node moves a few of the
        // face's.
        let carried = |at: usize| -> usize {
            (ir.meshes.iter())
                .filter_map(|mesh| mesh.skin.as_ref())
                .flat_map(|skin| {
                    (skin.vertex_joints.iter().zip(&skin.vertex_weights)).filter(
                        move |(joints, weights)| {
                            let weight: f32 = (joints.iter().zip(weights.iter()))
                                .filter(|&(&joint, _)| {
                                    skin.joints.get(usize::from(joint)) == Some(&at)
                                })
                                .map(|(_, &weight)| weight)
                                .sum();
                            weight >= 0.5
                        },
                    )
                })
                .count()
        };
        let counts: Vec<(&str, usize)> = named
            .iter()
            .map(|&at| (ir.nodes[at].name.as_str(), carried(at)))
            .collect();
        let balls = counts
            .iter()
            .filter(|&&(_, count)| count >= EYEBALL_VERTICES)
            .count();
        eyeballs += usize::from(balls > 0);
        found.push(format!("{game} {name}: {counts:?}"));
    }
    if looked == 0 {
        return Ok(not_installed(vfs::Game::Kotor1));
    }
    check(
        looked >= 3 && eyeballs == 0,
        format!(
            "{looked} heads, {eyeballs} with eyeballs of their own: {}",
            found.join("; ")
        ),
    )
}

/// An unkeyed head bone (`held_nodes`, as on Master Vandar whose `pause1` leaves
/// `Hturn_g` unkeyed) blended toward an overlaid clip (`pose_over` at weight < 1)
/// must have `Head::undo` applied before the clip poses it, or each frame's
/// head-look turn compounds onto the previous frame's blended transform.
fn blended_clip_does_not_compound() -> Result<String, String> {
    let mut made = Made::new(false);
    let head_entity = made.rest[3].0;
    let mut head = Head::default();
    let (eyes, _) = made.facing();
    // Target ~25 deg left and ~12 deg up, within (30, 15) deg arcs.
    let gaze = Gaze {
        at: eyes + Vec3::new(-0.7, 1.5, 0.32),
        arc: (30.0, 15.0),
        speed: TALK_TURN_DEG_S,
    };
    let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut made.world);
    let mut max_angle = 0.0f32;
    let mut ms = 0.0;
    // Settle the gaze for a few frames first, then fade an overlaid clip out
    // over 20 frames without calling at_rest on the unkeyed head bone.
    for step in 0..35 {
        let mut transforms = state.get_mut(&mut made.world).expect("transforms");
        head.undo(&made.bone, &mut transforms);
        for &(entity, at) in &made.rest {
            if entity != head_entity
                && let Ok(mut t) = transforms.get_mut(entity)
            {
                *t = at;
            }
        }
        if step >= 15 {
            let weight = 1.0 - (step - 15) as f32 / 20.0;
            if let Ok(mut t) = transforms.get_mut(head_entity) {
                t.rotation = t.rotation.slerp(Quat::IDENTITY, weight);
            }
        }
        head.turn(
            (Some(gaze), Vec3::Y, ms),
            (None, None, None),
            &made.bone,
            &mut transforms,
        );
        let (_, face) = made
            .bone
            .facing(&transforms)
            .unwrap_or((Vec3::ZERO, Vec3::Y));
        max_angle = max_angle.max(face.angle_between(Vec3::Y).to_degrees());
        ms += FRAME_MS;
    }
    // Clear the gaze and let the head return to rest.
    for _ in 0..40 {
        let mut transforms = state.get_mut(&mut made.world).expect("transforms");
        head.undo(&made.bone, &mut transforms);
        for &(entity, at) in &made.rest {
            if entity != head_entity
                && let Ok(mut t) = transforms.get_mut(entity)
            {
                *t = at;
            }
        }
        head.turn(
            (None, Vec3::Y, ms),
            (None, None, None),
            &made.bone,
            &mut transforms,
        );
        ms += FRAME_MS;
    }
    let (_, face_after) = made.facing();
    let end_angle = face_after.angle_between(Vec3::Y).to_degrees();
    check(
        max_angle < 40.0 && end_angle < 1.0,
        format!("peak {max_angle:.1}° during clip blend, settled {end_angle:.1}° after"),
    )
}
