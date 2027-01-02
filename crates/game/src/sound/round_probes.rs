//! The probes of the way a sound takes round a wall (`kjk sim probes`, group
//! "doorways", `round`), on the proving ground: two halves of a room with a
//! wall between them and a doorway 2 m wide in its middle. Everything is made
//! here, with no install.

use std::collections::BTreeSet;

use audio::{CAPTURE_RATE, Falloff, Listener, Mixer, Output, Sound, Way};
use bevy::math::Vec3;
use collision::UNIT;
use collision::nav::NavMesh;
use sim::determinism::{DOOR, ground_point, proving_ground};
use sim::probe::{Checks, check};

use super::echo_probes::{clip, jump};
use super::round::{Floor, Rounds};
use super::wall_probes::{FRAME_MS, doors, near, placed};
use super::walls::{Before, Doorways, Hearing, Held, Place, Playing, Reach, Walls, Within};

pub fn probes() -> Checks {
    vec![
        ("an open doorway lets a hidden sound out", open_door()),
        ("a shut door keeps it behind the wall", shut_door()),
        ("a sound over a stage comes through the doorway", stage()),
        ("a wall and a doorway are heard together", together()),
        ("a long way round leaves the wall louder", long_way()),
        ("a sound in the clear stays where it is", in_the_clear()),
        ("a sound that begins comes round at once", begins()),
        (
            "past a doorway a sound turns without a jump",
            walking_past(),
        ),
        ("a door that opens lets a sound out", door_opens()),
        ("a sound inside a wall is heard in its room", in_the_wall()),
        ("the character hears, the camera turns", two_ears()),
        ("the player's own hum stays in the middle", own_hum()),
        ("a sound that runs along does not trail", runs_along()),
    ]
}

/// The proving ground's floor: its halves and the doorway, which the door
/// stands in.
fn floor() -> NavMesh {
    let quad = |[x0, x1]: [f32; 2], [y0, y1]: [f32; 2]| {
        let [a, b, c, d] =
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| ground_point(x, y, 0.0));
        [[a, b, c], [a, c, d]]
    };
    let faces = [
        quad([-8.0, -0.1], [-6.0, 6.0]),
        quad([0.1, 8.0], [-6.0, 6.0]),
        quad([-0.1, 0.1], [-1.0, 1.0]),
    ]
    .concat();
    door_in(NavMesh::build(&faces, 0.0))
}

/// `mesh` with the door standing on the faces of the doorway.
fn door_in(mut mesh: NavMesh) -> NavMesh {
    let middle = Vec3::from_array(ground_point(0.0, 0.0, 0.0));
    for face in &mut mesh.faces {
        if middle.distance(Vec3::from_array(face.centre)) < 0.9 {
            face.entity = Some(DOOR);
        }
    }
    mesh
}

/// What stands round the listener of these probes.
struct Ground {
    level: sim::Level,
    mesh: NavMesh,
    /// The door shut, and open: its state, and the doors shut.
    shut: (Vec<u8>, BTreeSet<u32>),
    open: (Vec<u8>, BTreeSet<u32>),
}

impl Ground {
    fn new() -> Result<Ground, String> {
        let (shut, open) = doors()?;
        Ok(Ground {
            level: proving_ground(),
            mesh: floor(),
            shut: (shut, BTreeSet::from([DOOR])),
            open: (open, BTreeSet::new()),
        })
    }

    fn hearing(&self, open: bool, ear: [f32; 3]) -> Hearing<'_> {
        let (states, shut) = if open { &self.open } else { &self.shut };
        let floor = Floor {
            mesh: &self.mesh,
            shut,
        };
        Hearing {
            level: Before::Playing(&self.level),
            behind: Doorways::default(),
            doors: Some(states),
            rounds: Some(Rounds::new(floor, ear)),
            ear,
            eye: ear,
        }
    }
}

/// The listener and the sound of most of these: 3 m from the wall on either
/// side, and 3 m beside the doorway.
fn ear() -> [f32; 3] {
    ground_point(-3.0, -4.0, 1.5)
}

fn behind() -> [f32; 3] {
    ground_point(3.0, -4.0, 1.5)
}

fn way(from: [f32; 3], to: [f32; 3]) -> Vec3 {
    Vec3::from_array(to) - Vec3::from_array(from)
}

fn open_door() -> Result<String, String> {
    let ground = Ground::new()?;
    let reach = ground.hearing(true, ear()).begins(near(behind()));
    let heard_at = reach.heard_at.ok_or("it does not come round")?;
    let from = heard_at - Vec3::from_array(ear());
    // The corner of the doorway on this side of it. The sound is as loud as
    // can be, so it is not farther off than it is.
    let corner = way(ear(), ground_point(0.0, -1.0, 1.5));
    let off = from.angle_between(corner).to_degrees();
    let long = from.length();
    check(
        off < 3.0 && (5.9..6.1).contains(&long) && (0.4..0.7).contains(&reach.wall),
        format!(
            "heard {off:.1}° from the doorway's corner, as {long:.2} m off, {:.2} of the wall \
             left",
            reach.wall
        ),
    )
}

/// The same sound over a stage 40 cm high, which no floor leads onto.
fn stage() -> Result<String, String> {
    let mut ground = Ground::new()?;
    let without = ground.hearing(true, ear()).begins(near(behind()));
    let [a, b, c, d] =
        [[2.0, -5.0], [4.0, -5.0], [4.0, -3.0], [2.0, -3.0]].map(|[x, y]| ground_point(x, y, 0.4));
    let stage = NavMesh::build(&[[a, b, c], [a, c, d]], 0.0);
    let floor: Vec<_> = (ground.mesh.faces.iter())
        .chain(&stage.faces)
        .map(|face| face.corners)
        .collect();
    ground.mesh = door_in(NavMesh::build(&floor, 0.0));
    let hearing = ground.hearing(true, ear());
    let over = hearing.begins(near(behind()));
    let shut = ground.hearing(false, ear()).begins(near(behind()));
    let from = |reach: Reach| Some(reach.heard_at? - Vec3::from_array(ear()));
    let off = (from(without).zip(from(over)))
        .map(|(without, over)| without.angle_between(over).to_degrees())
        .ok_or("no route to one of them")?;
    check(
        ground.mesh.islands == 2 && off < 5.0 && over.wall < 0.8 && shut.heard_at.is_none(),
        format!(
            "{} floors apart, heard {off:.1}° from where it is without the stage, {:.2} of the \
             wall left; with the door shut {shut:?}",
            ground.mesh.islands, over.wall
        ),
    )
}

/// A sound through a wall and through a doorway: neither alone is as loud or
/// has as much treble as both.
fn together() -> Result<String, String> {
    let wall = Way {
        volume: 0.5,
        wall: 1.0,
    };
    let route = |volume: f32| Way { volume, wall: 0.4 };
    let treble = |way: Way| way.loud() * way.behind();
    let far = [0.3, 0.2, 0.1, 0.0].map(|volume| wall.and(route(volume)));
    let louder = (far.windows(2))
        .all(|pair| pair[0].loud() > pair[1].loud() && treble(pair[0]) > treble(pair[1]));
    let nothing = far[3];
    let both = far[1];
    let power = wall.loud().hypot(route(0.2).loud());
    check(
        louder
            && (nothing.loud() - wall.loud()).abs() < 1e-5
            && (nothing.wall - 1.0).abs() < 1e-5
            && (both.loud() - power).abs() < 1e-5,
        format!(
            "through the wall {:.3} with {:.3} of treble, both {:.3} with {:.3}",
            wall.loud(),
            treble(wall),
            both.loud(),
            treble(both)
        ),
    )
}

fn shut_door() -> Result<String, String> {
    let ground = Ground::new()?;
    let reach = ground.hearing(false, ear()).begins(near(behind()));
    check(
        reach.heard_at.is_none() && reach.wall == 1.0,
        format!("{reach:?}"),
    )
}

/// A sound that carries 8 m, half a metre behind the wall and 5 m from the
/// doorway.
fn long_way() -> Result<String, String> {
    let ground = Ground::new()?;
    let place = Place {
        falloff: Falloff::Range {
            near: 1.0 / UNIT,
            far: 8.0 / UNIT,
            placed: true,
        },
        ..near(ground_point(0.5, -5.5, 1.5))
    };
    let reach = (ground.hearing(true, ground_point(-0.5, -5.5, 1.5))).begins(place);
    check(
        reach.heard_at.is_none() && reach.wall == 1.0,
        format!("{reach:?}"),
    )
}

fn in_the_clear() -> Result<String, String> {
    let ground = Ground::new()?;
    let places = [
        (ear(), ground_point(-5.0, 3.0, 1.0)),
        (ground_point(-3.0, 0.0, 1.5), ground_point(3.0, 0.0, 1.5)),
    ];
    let reach = places.map(|(ear, at)| ground.hearing(true, ear).begins(near(at)));
    check(reach == [Reach::default(); 2], format!("{reach:?}"))
}

/// The first frame of a sound that begins, and the next.
fn begins() -> Result<String, String> {
    let ground = Ground::new()?;
    let mut walls = Walls::default();
    let hearing = ground.hearing(true, ear());
    let first = hearing.begins(near(behind()));
    let playing = Playing {
        id: 1,
        place: near(behind()),
        reach: first,
    };
    walls.step(Some(&hearing), (0.0, false), &[playing], &[]);
    let next = walls
        .step(Some(&hearing), (FRAME_MS, false), &[playing], &[])
        .0[0];
    let moved = (first.heard_at.zip(next.heard_at)).map(|(first, next)| first.distance(next));
    check(
        moved.is_some_and(|moved| moved < 0.01) && first.wall == next.wall,
        format!("moved by {moved:?} m in the next frame"),
    )
}

/// The listener walks along the wall at 4 m a second, past the doorway and
/// on. The sound stands still behind the wall.
fn walking_past() -> Result<String, String> {
    let ground = Ground::new()?;
    let mut walls = Walls::default();
    let mut reach = Reach::default();
    let mut last: Option<Vec3> = None;
    let (mut most, mut round) = (0.0f32, 0);
    let frames = 150;
    for frame in 0..frames {
        let ear = ground_point(-2.0, -5.0 + frame as f32 * 4.0 / 60.0, 1.5);
        let hearing = ground.hearing(true, ear);
        let place = near(ground_point(4.0, -2.0, 1.5));
        if frame == 0 {
            reach = hearing.begins(place);
        }
        let playing = Playing {
            id: 1,
            place,
            reach,
        };
        let now = f64::from(frame) * FRAME_MS;
        reach = walls.step(Some(&hearing), (now, false), &[playing], &[]).0[0];
        round += u32::from(reach.heard_at.is_some());
        let at = reach.heard_at.unwrap_or(Vec3::from_array(place.at));
        let from = at - Vec3::from_array(ear);
        most = most.max(last.map_or(0.0, |last| last.angle_between(from).to_degrees()));
        last = Some(from);
    }
    check(
        most < 6.0 && round > 40 && round < frames,
        format!("turns by at most {most:.1}° in a frame, comes round in {round} of {frames}"),
    )
}

/// A steady tone behind the wall, and the door opens: how long it takes to
/// come out, how much louder it is then, and whether that clicks.
fn door_opens() -> Result<String, String> {
    let ground = Ground::new()?;
    let turn = std::f32::consts::TAU * 300.0 / CAPTURE_RATE as f32;
    let tone = clip((0..CAPTURE_RATE * 3).map(|at| (at as f32 * turn).sin() * 0.5))?;
    let run = |opens: bool| -> Result<(Vec<f32>, Option<u32>), String> {
        let mut walls = Walls::default();
        let mut mixer = Mixer::new(Output::Capture)?;
        let ear = ear();
        mixer.listen(Listener {
            origin: Vec3::from_array(ear) / UNIT,
            ..Listener::default()
        });
        mixer.advance(0.0);
        let at = Vec3::from_array(behind()) / UNIT;
        mixer.play_at(
            0.0,
            Sound {
                clip: tone.clone(),
                ..placed(10, at, 1.0)?
            },
        );
        let mut mix = mixer.advance(FRAME_MS);
        let mut out = None;
        for frame in 1..90u32 {
            let hearing = ground.hearing(opens && frame >= 30, ear);
            let sound = (mixer.hideable().next()).ok_or("the tone has ended")?;
            let playing = Playing {
                id: sound.id,
                place: near(behind()),
                reach: Reach {
                    wall: sound.wall,
                    heard_at: sound.heard_at.map(|at| at * UNIT),
                },
            };
            let now = f64::from(frame) * FRAME_MS;
            let reach = walls.step(Some(&hearing), (now, false), &[playing], &[]).0[0];
            mixer.set_wall(sound.id, reach.wall);
            mixer.set_heard_at(sound.id, reach.heard_at.map(|at| at / UNIT));
            if reach.wall < 0.6 && out.is_none() {
                out = Some(frame - 30);
            }
            mix.extend(mixer.advance(now + FRAME_MS));
        }
        Ok((mix, out))
    };
    let ((opens, out), (shut, _)) = (run(true)?, run(false)?);
    let out = f64::from(out.ok_or("it never comes out")?) * FRAME_MS;
    let late = CAPTURE_RATE as usize * 2;
    let loud = |mix: &[f32]| {
        mix.iter()
            .fold(0.0f32, |most, sample| most.max(sample.abs()))
    };
    let louder = 20.0 * (loud(&opens[late..]) / loud(&shut[late..])).log10();
    // Past the tone's own start.
    let steps = jump(&opens[2000..]) / (loud(&opens) * turn);
    check(
        (50.0..350.0).contains(&out) && louder > 3.0 && steps < 1.3,
        format!(
            "out {out:.0} ms after the door opened, {louder:.1} dB louder, steps {steps:.2} \
             times the tone's own"
        ),
    )
}

/// A sound object 0.8 m behind a wall of the second half of the room, as vents
/// and computer panels stand: every line to it is blocked. It is open where the
/// wall is, so it is clear in its half, comes round through the open door from
/// the other half, and is behind a wall there when the door is shut. One that
/// stands free is open where it stands.
fn in_the_wall() -> Result<String, String> {
    let ground = Ground::new()?;
    let falloff = Falloff::Range {
        near: 1.0 / UNIT,
        far: 20.0 / UNIT,
        placed: true,
    };
    let at = ground_point(4.0, 6.8, 1.0);
    let free = ground_point(4.0, 4.0, 1.0);
    let within = ground_point(4.0, 2.0, 1.7);
    let across = ground_point(-3.0, -4.0, 1.7);
    let mut walls = Walls::default();
    walls.enter(Some(Within::Playing([0, 0])));
    let mut heard = |open: bool, ear: [f32; 3], at: [f32; 3]| {
        let hearing = ground.hearing(open, ear);
        let core = walls.side(&hearing, at, falloff);
        let place = Place {
            at,
            core,
            falloff,
            behind: None,
        };
        (hearing.hides(at), core, hearing.begins(place))
    };
    let (buried, core, inside) = heard(false, within, at);
    let (_, stands, clear) = heard(false, within, free);
    let (_, _, shut) = heard(false, across, at);
    let (_, _, round) = heard(true, across, at);
    let gap = way(at, core).length();
    check(
        buried == 1.0
            && (0.75..1.2).contains(&gap)
            && inside == Reach::default()
            && stands == free
            && clear == Reach::default()
            && shut.wall == 1.0
            && shut.heard_at.is_none()
            && round.wall < 1.0
            && round.heard_at.is_some(),
        format!(
            "{buried} of it is hidden where it stands; open {gap:.2} m from there, it is heard \
             {inside:?} in its half, {shut:?} from the other, {round:?} with the door open"
        ),
    )
}

/// The character is on one side of the wall and its camera on the other: the
/// walls go by the character, and the side a sound comes from by the camera.
fn two_ears() -> Result<String, String> {
    let ground = Ground::new()?;
    let hearing = |open: bool, ear: [f32; 3], eye: [f32; 3]| Hearing {
        eye,
        ..ground.hearing(open, ear)
    };
    let beside = ground_point(1.5, -4.0, 1.7);
    let clear = hearing(false, beside, ear()).begins(near(behind()));
    let hidden = hearing(false, ear(), beside).begins(near(behind()));
    // Both on the far side, the camera 3 m behind the character.
    let camera = ground_point(-6.0, -4.0, 1.5);
    let round = hearing(true, ear(), camera).begins(near(behind()));
    let from = round.heard_at.ok_or("it does not come round")? - Vec3::from_array(camera);
    let corner = way(camera, ground_point(0.0, -1.0, 1.5));
    let off = from.angle_between(corner).to_degrees();
    check(
        clear == Reach::default() && hidden.wall == 1.0 && off < 3.0,
        format!(
            "the character beside the sound hears {clear:?}, behind the wall {hidden:?}; its \
             camera {off:.1}° from the doorway's corner"
        ),
    )
}

/// The player's own hum, which is at the camera, while the camera runs along the
/// far side of the wall from the character, the way round leading to it. The same
/// hum of somebody else is heard from the doorway, and becomes the player's own
/// halfway.
fn own_hum() -> Result<String, String> {
    let ground = Ground::new()?;
    let hears = |own: &dyn Fn(u32) -> bool| -> Vec<Reach> {
        let mut walls = Walls::default();
        (0..60)
            .map(|frame| {
                let eye = ground_point(3.0, frame as f32 * 0.08 - 5.0, 1.5);
                let hearing = Hearing {
                    eye,
                    ..ground.hearing(true, ear())
                };
                let held = Held {
                    name: "hum",
                    who: Some(1),
                    own: own(frame),
                    place: near(eye),
                    heard: true,
                };
                let now = f64::from(frame) * FRAME_MS;
                walls.step(Some(&hearing), (now, false), &[], &[held]).1[0].1
            })
            .collect()
    };
    let own = hears(&|_| true);
    let other = hears(&|_| false);
    let taken = hears(&|frame| frame >= 30);
    let stays = |heard: &[Reach]| heard.iter().all(|reach| *reach == Reach::default());
    let moved = |heard: &[Reach]| {
        heard
            .iter()
            .filter(|reach| reach.heard_at.is_some())
            .count()
    };
    check(
        stays(&own) && moved(&other) == 60 && moved(&taken[..30]) == 30 && stays(&taken[30..]),
        format!(
            "of 60 frames it is heard from elsewhere in {}, somebody else's in {}, one that \
             becomes the player's in {}",
            moved(&own),
            moved(&other),
            moved(&taken)
        ),
    )
}

/// Somebody 2 m beside the listener, last heard from a doorway 2 m off, is now in
/// the clear, and both run at 5 m a second: how long until the sound is where they
/// are.
fn runs_along() -> Result<String, String> {
    let ground = Ground::new()?;
    let mut walls = Walls::default();
    let mut there = None;
    for frame in 0..100u32 {
        let along = frame as f32 * 5.0 / 60.0 - 4.5;
        let listener = ground_point(-5.0, along, 1.5);
        let runner = ground_point(-3.0, along, 1.5);
        let hearing = ground.hearing(true, listener);
        if frame == 0 {
            // After a pause every sound is at once where it belongs.
            walls.step(Some(&hearing), (-FRAME_MS, false), &[], &[]);
        }
        let playing = Playing {
            id: 1,
            place: near(runner),
            reach: Reach {
                wall: 0.0,
                heard_at: Some(Vec3::from_array(ground_point(-5.0, along + 2.0, 1.5))),
            },
        };
        let now = f64::from(frame) * FRAME_MS;
        let reach = walls.step(Some(&hearing), (now, false), &[playing], &[]).0[0];
        if reach.heard_at.is_none() && there.is_none() {
            there = Some(now);
        }
    }
    let there = there.ok_or("it trails behind for as long as they run")?;
    check(
        (200.0..700.0).contains(&there),
        format!("heard from its own place after {there:.0} ms"),
    )
}
