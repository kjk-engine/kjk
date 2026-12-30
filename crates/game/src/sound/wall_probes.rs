//! The probes of what a sound loses on its way to the listener (`kjk sim
//! probes`, group "walls and distance"): how much of it a wall hides
//! (`walls`), and what the mixer does with that (`audio::through`).
//! Everything is made here, with no install.

use std::collections::BTreeSet;
use std::sync::Arc;

use audio::{CAPTURE_RATE, Channel, Emitter, Falloff, Holder, Listener, Mixer, Output, Sound, Way};
use bevy::math::{Affine3A, Vec2, Vec3};
use collision::{BoxWorld, Solid};
use sim::determinism::{ground_point, proving_ground};
use sim::probe::{Checks, check};

use super::echo_probes::{HANGAR, clip, holder, level, noise, run, sound};
use super::walls::{Before, Doorways, Hearing, Held, MOST_CHECKS, Place, Playing, Reach, Walls};
use crate::doorway_walls::WallsBehind;
use crate::doorways::{SeenDoorway, Step};

pub fn probes() -> Checks {
    vec![
        ("a shut door hides a sound, an open one does not", {
            walls_and_doors()
        }),
        ("a corner hides a sound bit by bit", corner()),
        ("a loop that moves fades behind a wall", moving_loop()),
        ("a door that shuts muffles a sound that plays", door_shuts()),
        ("engines that pass stay the same sounds", engines_pass()),
        ("forty sounds take turns", turns()),
        ("near and in the clear a sound stays the same", untouched()),
        ("a wall takes more of the high sounds", tone()),
        ("a wall does not click", quiet_change()),
        ("a loop's holders share their walls", shared_loop()),
        ("a voice left behind is not heard from its corner", {
            left_behind()
        }),
        ("a sound in another cell comes through the doorway", {
            through_a_doorway()
        }),
        ("far off a sound is duller and echoes more", far_off()),
        ("heard everywhere is in both ears alike", everywhere()),
    ]
}

/// A door shut, open, and a wall beside the way to a sound: the case the
/// old rule of one line was held to.
pub(super) fn walls_and_doors() -> Result<String, String> {
    let left = ground_point(-2.0, 0.0, 1.0);
    let right = ground_point(2.0, 0.0, 1.0);
    let beside_wall = ground_point(0.05, 3.0, 1.0);
    let (shut, open) = doors()?;
    let level = proving_ground();
    let hides = |doors: &[u8], at: [f32; 3]| {
        let hearing = Hearing {
            level: Before::Playing(&level),
            behind: Doorways::default(),
            doors: Some(doors),
            rounds: None,
            ear: left,
            eye: left,
        };
        hearing.hides(at)
    };
    let (blocked, clear) = (hides(&shut, right), hides(&open, right));
    let side = hides(&shut, beside_wall);
    check(
        blocked == 1.0 && clear == 0.0 && side == 0.0,
        format!("hidden: door shut {blocked}, open {clear}; beside a wall {side}"),
    )
}

/// The proving ground's door shut and open, as the lines take them.
pub(super) fn doors() -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), proving_ground())
        .map_err(|error| error.to_string())?;
    let snapshot = world.snapshot();
    let level = world.level();
    let states = "the proving ground has no doors";
    Ok((
        level.states_in(&snapshot).ok_or(states)?,
        level.states_open_in(&snapshot).ok_or(states)?,
    ))
}

/// The listener walks past the open doorway, 2 cm at a time, and a sound
/// stands 3 m behind it.
fn corner() -> Result<String, String> {
    let level = proving_ground();
    let (_, open) = doors()?;
    let shares: Vec<f32> = (0..=200)
        .map(|step| {
            let hearing = Hearing {
                level: Before::Playing(&level),
                behind: Doorways::default(),
                doors: Some(&open),
                rounds: None,
                ear: ground_point(-3.0, 1.0 + step as f32 * 0.02, 1.0),
                eye: ground_point(-3.0, 1.0 + step as f32 * 0.02, 1.0),
            };
            hearing.hides(ground_point(3.0, -1.5, 1.0))
        })
        .collect();
    let most = (shares.windows(2))
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    let seen: std::collections::BTreeSet<u32> = shares
        .iter()
        .map(|share| (share * 5.0).round() as u32)
        .collect();
    check(
        most < 0.21 && seen.len() == 6,
        format!("steps of at most {most:.2}, fifths seen {seen:?}"),
    )
}

pub(super) const FRAME_MS: f64 = 1000.0 / 60.0;

/// How far a character runs in one frame, in metres.
const FRAME_M: f32 = 0.08;

/// A sound at `at` (metres) that falls off as most do.
pub(super) fn near(at: [f32; 3]) -> Place {
    Place {
        at,
        core: at,
        falloff: Falloff::Normal,
        behind: None,
    }
}

/// A humming character walks behind the wall at 4.5 m a second, and back.
fn moving_loop() -> Result<String, String> {
    let level = proving_ground();
    let (_, open) = doors()?;
    let mut walls = Walls::default();
    let mut shares = Vec::new();
    let mut numbers = std::collections::BTreeSet::new();
    for frame in 0..210u32 {
        // Five metres along the wall, a while there, back, and a while there.
        let along = frame.min(180u32.saturating_sub(frame)).min(66);
        let at = ground_point(3.0, along as f32 * 4.5 / 60.0, 1.0);
        let held = Held {
            name: "hum",
            who: None,
            own: false,
            place: near(at),
            heard: true,
        };
        let hearing = Hearing {
            level: Before::Playing(&level),
            behind: Doorways::default(),
            doors: Some(&open),
            rounds: None,
            ear: ground_point(-3.0, 0.0, 1.0),
            eye: ground_point(-3.0, 0.0, 1.0),
        };
        let now = f64::from(frame) * FRAME_MS;
        let (id, reach) = walls.step(Some(&hearing), (now, false), &[], &[held]).1[0];
        numbers.insert(id);
        shares.push(reach.wall);
    }
    let most = (shares.windows(2))
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    let (first, behind, last) = (shares[0], shares[90], shares[209]);
    check(
        first == 0.0 && behind == 1.0 && last == 0.0 && most < 0.06 && numbers.len() == 1,
        format!(
            "{first} at first, {behind} behind the wall, {last} back; at most {most:.3} a \
             frame, numbered {numbers:?}"
        ),
    )
}

/// A sound that plays, a door that shuts before it, and how long it takes
/// to be hidden. The listener stands still.
fn door_shuts() -> Result<String, String> {
    let level = proving_ground();
    let (shut, open) = doors()?;
    let mut walls = Walls::default();
    let mut wall = 0.0;
    let mut taken = None;
    for frame in 0..60u32 {
        let hearing = Hearing {
            level: Before::Playing(&level),
            behind: Doorways::default(),
            doors: Some(if frame < 10 { &open } else { &shut }),
            rounds: None,
            ear: ground_point(-3.0, 0.0, 1.0),
            eye: ground_point(-3.0, 0.0, 1.0),
        };
        let playing = Playing {
            id: 7,
            place: near(ground_point(3.0, 0.0, 1.0)),
            reach: Reach {
                wall,
                heard_at: None,
            },
        };
        let now = f64::from(frame) * FRAME_MS;
        wall = walls.step(Some(&hearing), (now, false), &[playing], &[]).0[0].wall;
        if frame < 10 && wall != 0.0 {
            return Err(format!("hidden {wall} behind an open door"));
        }
        if wall == 1.0 && taken.is_none() {
            taken = Some(f64::from(frame - 10) * FRAME_MS);
        }
    }
    let taken = taken.ok_or("never hidden")?;
    check(
        (250.0..400.0).contains(&taken),
        format!("hidden {taken:.0} ms after the door shut"),
    )
}

/// How far the origin of the other cell is from that of the shown one, in metres.
const APART_M: i64 = 100;

/// The number of the portal between them.
const PORTAL: u32 = 7;

/// Two cells with a doorway of 2 m between them, and the way from the second one to the first one.
/// The wall of the first one is at the origin. Behind it is the solid hull of the second one, in
/// which nobody has made a hole. The rooms of the second one are only in its own cell.
fn two_cells() -> ([sim::Level; 2], SeenDoorway) {
    let wall = |x: f32| {
        let part = |low: f32, high: f32| Solid::level([x, low, -1.0], [x + 0.2, high, 4.0]);
        BoxWorld::new().with(part(-9.0, -1.0)).with(part(1.0, 9.0))
    };
    let hull = Solid::level([0.4, -9.0, -1.0], [20.0, 9.0, 4.0]);
    let far = APART_M as f32;
    let level = |name: &str, solids: BoxWorld| {
        let anims = sim::motion::AnimTable::stand_in();
        sim::Level::new(name, Arc::new(solids), Arc::new(anims))
    };
    let doorway = SeenDoorway {
        portal: PORTAL,
        cell: sim::CellId(2),
        way: sim::RigidXform::by_mm([-1_000 * APART_M, 0, 0]),
        at: Affine3A::from_translation(Vec3::new(0.1, 0.0, 1.0)),
        half: Vec2::new(1.0, 1.25),
    };
    (
        [
            level("ship", wall(0.0).with(hull)),
            level("station", wall(far)),
        ],
        doorway,
    )
}

/// Somebody makes a sound in the cell behind a doorway. In front of the open doorway nothing hides
/// it. From the side it comes round the edge of the doorway and is duller. With the door shut it is
/// hidden like behind a wall, and it comes from the door. A step into that cell does not move a sound
/// that plays.
fn through_a_doorway() -> Result<String, String> {
    let ([ship, station], doorway) = two_cells();
    let world = sim::SimWorld::new(sim::WorldConfig::one_seat(), station.clone());
    let snapshot = Arc::new(world.map_err(|error| error.to_string())?.snapshot());
    let mut open = WallsBehind::default();
    open.show([(doorway, &station, Arc::clone(&snapshot))]);
    let (front, side) = ([-3.0, 0.0, 1.0], [-1.0, 4.0, 1.0]);
    let place = |at: [f32; 3]| Place {
        behind: Some(PORTAL),
        ..near(at)
    };
    let sound = place([6.0, 0.0, 1.0]);
    let hearing = |ear: [f32; 3], is_open: bool| Hearing {
        level: Before::Playing(&ship),
        behind: Doorways {
            open: is_open.then_some(&open),
            shut: if is_open {
                &[]
            } else {
                std::slice::from_ref(&doorway)
            },
        },
        doors: None,
        rounds: None,
        ear,
        eye: ear,
    };
    // The angle between the direction in which it is heard and the middle of the doorway.
    let off_door = |ear: [f32; 3], reach: Reach| {
        let (ear, middle) = (Vec3::from_array(ear), Vec3::from(doorway.at.translation));
        let heard_at = reach.heard_at.unwrap_or(Vec3::from_array(sound.at));
        (heard_at - ear).angle_between(middle - ear).to_degrees()
    };
    let ahead = hearing(front, true).begins(sound);
    let beside = hearing(side, true).begins(sound);
    let shut = hearing(front, false).begins(sound);
    let own = hearing(front, true).hides(sound.at);
    let turned = off_door(side, beside);
    // The listener comes through the doorway while the sound plays.
    let step = Step {
        before: 1,
        portal: PORTAL,
        from: sim::CellId(1),
        way: doorway.way.inverse(),
    };
    let mut walls = Walls::default();
    let playing = |place: Place, reach: Reach| Playing {
        id: 3,
        place,
        reach,
    };
    let over = |at: Vec3| step.place(at).to_array();
    let [start, corner, end] = [[-2.0, 4.0], [-0.6, 0.4], [3.0, 0.1]];
    let [start, corner, end] = [start, corner, end].map(|[x, y]: [f32; 2]| Vec3::new(x, y, 1.0));
    let ears = [(start, corner), (corner, end)]
        .into_iter()
        .flat_map(|(from, to)| {
            let frames = (from.distance(to) / FRAME_M).ceil() as u32;
            (0..frames).map(move |frame| from.lerp(to, frame as f32 / frames as f32))
        });
    // How far the sound moves and how much of it is hidden or comes free from one frame to the next,
    // at the step and in all the other frames.
    let (mut moves, mut hides) = ([0.0f32; 2], [0.0f32; 2]);
    let (mut reach, mut was_inside) = (Reach::default(), false);
    for (frame, ear) in std::iter::repeat_n(start, 60).chain(ears).enumerate() {
        let is_inside = ear.x > 0.15;
        let is_step = is_inside && !was_inside;
        was_inside = is_inside;
        if is_step {
            walls.move_along(&step);
            reach.heard_at = reach.heard_at.map(|at| step.place(at));
        }
        let hears = if is_inside {
            Hearing {
                level: Before::Playing(&station),
                behind: Doorways::default(),
                ear: over(ear),
                eye: over(ear),
                ..hearing(ear.to_array(), true)
            }
        } else {
            hearing(ear.to_array(), true)
        };
        let from = if is_inside {
            near(over(Vec3::from_array(sound.at)))
        } else {
            sound
        };
        let now = frame as f64 * FRAME_MS;
        let next = walls
            .step(Some(&hears), (now, false), &[playing(from, reach)], &[])
            .0[0];
        let heard_at = |reach: Reach, at: [f32; 3]| reach.heard_at.unwrap_or(Vec3::from_array(at));
        let was = heard_at(reach, from.at);
        // The first second is for the sound to come to its place.
        if frame >= 60 {
            let side = usize::from(!is_step);
            moves[side] = moves[side].max(was.distance(heard_at(next, from.at)));
            hides[side] = hides[side].max((next.wall - reach.wall).abs());
        }
        reach = next;
    }
    check(
        ahead.wall == 0.0
            && (0.01..1.0).contains(&beside.wall)
            && turned < 20.0
            && shut.wall > beside.wall
            && off_door(front, shut) < 1.0
            && own == 1.0
            && was_inside
            && moves[0] <= moves[1] + 0.01
            && hides[0] <= hides[1] + 0.01,
        format!(
            "in front of the doorway {:.2} of the sound is hidden, from the side {:.2} and it comes from {turned:.0} degrees beside the middle of the doorway, and behind the shut door {:.2}. Without the doorway the hull would hide {own:.2}. The listener walks through the doorway. In the frame of the step the sound moves by {:.2} m, and in another frame by at most {:.2} m. What is hidden changes by {:.3}, and in another frame by at most {:.3}",
            ahead.wall, beside.wall, shut.wall, moves[0], moves[1], hides[0], hides[1]
        ),
    )
}

/// Two ships with the same engine fly past each other and past the listener at 300 m
/// a second, 5 m in a frame. Each is one sound all the way, as its number says.
fn engines_pass() -> Result<String, String> {
    let level = proving_ground();
    let (shut, _) = doors()?;
    let mut walls = Walls::default();
    let mut numbers = [BTreeSet::new(), BTreeSet::new()];
    for frame in 0..120u32 {
        let along = (frame as f32 - 60.0) * 5.0;
        let ear = ground_point(-1.5, 0.0, 1.0);
        let hearing = Hearing {
            level: Before::Playing(&level),
            behind: Doorways::default(),
            doors: Some(&shut),
            rounds: None,
            ear,
            eye: ear,
        };
        let held = [(7, along), (9, -along)].map(|(craft, along)| Held {
            name: "engine",
            who: Some(craft),
            own: false,
            place: near(ground_point(along, 20.0, 30.0)),
            heard: true,
        });
        let now = f64::from(frame) * FRAME_MS;
        let (_, reached) = walls.step(Some(&hearing), (now, false), &[], &held);
        for (numbers, (id, _)) in numbers.iter_mut().zip(reached) {
            numbers.insert(id);
        }
    }
    let [one, other] = &numbers;
    check(
        one.len() == 1 && other.len() == 1 && one != other,
        format!("the ships have the numbers {one:?} and {other:?} on their way"),
    )
}

/// Forty sounds round a listener who runs: how many are looked at in one
/// frame, and how long one waits.
fn turns() -> Result<String, String> {
    let level = proving_ground();
    let (shut, _) = doors()?;
    let mut walls = Walls::default();
    let playing: Vec<Playing> = (0..32)
        .map(|n| Playing {
            id: n,
            place: near(ground_point(n as f32 * 0.4 - 6.0, 2.0, 1.0)),
            reach: Reach::default(),
        })
        .collect();
    let held: Vec<Held> = (0..8)
        .map(|n| {
            // Further apart than one of them could have moved.
            let at = ground_point((n % 4) as f32 * 3.0 - 5.0, (n / 4) as f32 * 4.0 - 4.0, 1.0);
            Held {
                name: "hum",
                who: None,
                own: false,
                place: near(at),
                heard: true,
            }
        })
        .collect();
    for frame in 0..240u32 {
        let hearing = Hearing {
            level: Before::Playing(&level),
            behind: Doorways::default(),
            doors: Some(&shut),
            rounds: None,
            // Running to and fro at 9 m a second: due again every frame.
            ear: ground_point(-1.5, ((frame % 40) as f32 - 20.0) * 0.15, 1.0),
            eye: ground_point(-1.5, ((frame % 40) as f32 - 20.0) * 0.15, 1.0),
        };
        walls.step(
            Some(&hearing),
            (f64::from(frame) * FRAME_MS, false),
            &playing,
            &held,
        );
    }
    check(
        walls.most == MOST_CHECKS && walls.waited <= 6,
        format!(
            "{} looked at in a frame at most, one waited {} frames at most",
            walls.most, walls.waited
        ),
    )
}

/// A long noise at `at` (units), `wall` of it hidden.
pub(super) fn placed(ms: u32, at: Vec3, wall: f32) -> Result<Sound, String> {
    Ok(Sound {
        emitter: Emitter {
            at,
            entity: None,
            falloff: Falloff::Normal,
        },
        wall,
        ..sound(clip(noise(ms))?)?
    })
}

/// 100 units before the listener, whose right is +Y.
pub(super) const NEAR: Vec3 = Vec3::new(100.0, 0.0, 0.0);

/// The mix of `sound` for `ms`, in a room without an echo.
fn heard(sound: Sound, ms: f64) -> Result<Vec<f32>, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    mixer.play_at(0.0, sound);
    Ok(run(&mut mixer, ms))
}

/// The same sound as the world's, which goes through the filters, and as the
/// interface's, which does not.
fn untouched() -> Result<String, String> {
    let near = placed(400, NEAR, 0.0)?;
    let world = heard(near.clone(), 480.0)?;
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    mixer.play_now(near);
    let plain = run(&mut mixer, 480.0);
    let differ = (world.iter().zip(&plain))
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    check(
        differ == 0 && world.len() == plain.len() && level(&plain, 0, 400) > 0.01,
        format!("{differ} of {} samples differ", plain.len()),
    )
}

/// The low (under `hz`) and the high part of the left ear, in dB.
pub(super) fn bands(mix: &[f32], low_hz: f32, high_hz: f32) -> (f32, f32) {
    let part = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / CAPTURE_RATE as f32).exp();
    let (mut low, mut high) = ([0.0f32; 4], [0.0f32; 4]);
    let (mut lows, mut highs) = (0.0f64, 0.0f64);
    // Four poles each, so what is just past the edge does not count.
    for sample in mix.iter().step_by(2) {
        let (mut under, mut over) = (*sample, *sample);
        for (low, high) in low.iter_mut().zip(&mut high) {
            *low += part(low_hz) * (under - *low);
            under = *low;
            *high += part(high_hz) * (over - *high);
            over -= *high;
        }
        lows += f64::from(under).powi(2);
        highs += f64::from(over).powi(2);
    }
    let db = |power: f64| 10.0 * power.log10() as f32;
    (db(lows), db(highs))
}

fn tone() -> Result<String, String> {
    let of = |wall: f32| -> Result<(f32, f32), String> {
        Ok(bands(
            &heard(placed(1000, NEAR, wall)?, 1000.0)?,
            200.0,
            4000.0,
        ))
    };
    let (clear, half, behind) = (of(0.0)?, of(0.5)?, of(1.0)?);
    let lost = |to: (f32, f32)| (clear.0 - to.0, clear.1 - to.1);
    let ((low, high), (low_half, high_half)) = (lost(behind), lost(half));
    check(
        (6.0..10.0).contains(&low)
            && high > 20.0
            && low_half < low
            && high_half < high
            && high_half > low_half,
        format!(
            "behind a wall {low:.1} dB less under 200 Hz and {high:.1} dB less over 4 kHz; \
             half hidden {low_half:.1} and {high_half:.1} dB"
        ),
    )
}

/// The wall before a steady low tone comes and goes at once: the mix makes
/// no larger step from sample to sample than the tone itself does.
fn quiet_change() -> Result<String, String> {
    let tone =
        clip((0..CAPTURE_RATE).map(|at| {
            (at as f32 * std::f32::consts::TAU * 220.0 / CAPTURE_RATE as f32).sin() * 0.5
        }))?;
    let play = |changes: bool| -> Result<Vec<f32>, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.advance(0.0);
        mixer.play_at(
            0.0,
            Sound {
                clip: tone.clone(),
                ..placed(1, NEAR, 0.0)?
            },
        );
        let mut mix = run(&mut mixer, 200.0);
        for turn in 0..8 {
            let ids: Vec<u64> = mixer.hideable().map(|sound| sound.id).collect();
            if ids.len() != 1 {
                return Err(format!("{} sounds a wall can hide, not 1", ids.len()));
            }
            if changes {
                mixer.set_wall(ids[0], if turn % 2 == 0 { 1.0 } else { 0.0 });
            }
            mix.extend(run(&mut mixer, 80.0));
        }
        Ok(mix)
    };
    let step = super::echo_probes::jump;
    let (changing, steady) = (play(true)?, play(false)?);
    let quieter = level(&changing, 230, 280) / level(&steady, 230, 280);
    check(
        step(&changing) < step(&steady) * 1.3 && (0.3..0.5).contains(&quieter),
        format!(
            "steps {:.4} against {:.4}; behind the wall at {quieter:.2}",
            step(&changing),
            step(&steady)
        ),
    )
}

/// Two hold one hum, one of them behind a wall: louder and brighter than
/// with both behind it, and less than with none.
fn shared_loop() -> Result<String, String> {
    let hum = clip(noise(500))?;
    let of = |held: [f32; 2]| -> Result<(f32, f32), String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.advance(0.0);
        let mut mix = Vec::new();
        for step in 1..=60 {
            for (id, wall) in held.into_iter().enumerate() {
                let holder = Holder {
                    id: id as u64,
                    at: NEAR,
                    falloff: Falloff::Normal,
                    wall,
                    ..holder(0.4)
                };
                mixer.hold("hum", &hum, holder);
            }
            mix.extend(mixer.advance(f64::from(step) * 16.0));
        }
        Ok(bands(&mix, 200.0, 4000.0))
    };
    let (none, one, both) = (of([0.0, 0.0])?, of([1.0, 0.0])?, of([1.0, 1.0])?);
    check(
        none.0 > one.0 && one.0 > both.0 && none.1 > one.1 && one.1 > both.1 + 6.0,
        format!("low, high in dB: in the clear {none:.1?}, one behind {one:.1?}, both {both:.1?}"),
    )
}

/// A click close by and one near the end of its range, in a hangar: what
/// the distance does to its high sounds and to its echo.
fn far_off() -> Result<String, String> {
    let far = Vec3::new(1300.0, 0.0, 0.0);
    let listener = Listener::default();
    let emitter = Emitter {
        at: far,
        entity: None,
        falloff: Falloff::Normal,
    };
    let volume = audio::spatial::volume(&listener, &emitter);
    let of = |at: Vec3| -> Result<(f32, f32, f32), String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_echo(1.0);
        mixer.set_room(HANGAR);
        mixer.advance(0.0);
        mixer.advance(1000.0);
        mixer.play_at(1000.0, placed(10, at, 0.0)?);
        let mix = run(&mut mixer, 1000.0);
        // The echo of a hangar begins after 30 ms.
        let (low, high) = bands(&mix[..(CAPTURE_RATE / 50) as usize * 2], 300.0, 8000.0);
        Ok((low, high, level(&mix, 100, 900) / level(&mix, 0, 20)))
    };
    let (near_by, far_off) = (of(NEAR)?, of(far)?);
    let duller = (near_by.1 - near_by.0) - (far_off.1 - far_off.0);
    let echoes = far_off.2 / near_by.2;
    let way = Way { volume, wall: 0.0 };
    check(
        (2.0..7.0).contains(&duller) && (echoes / way.echo() - 1.0).abs() < 0.35 && echoes > 1.5,
        format!(
            "at a volume of {volume:.2} the high sounds lose {duller:.1} dB more than the low, \
             and the echo is {echoes:.2} times as loud against the sound (set to {:.2})",
            way.echo()
        ),
    )
}

/// A sound that is heard alike everywhere, given places all round the
/// listener, near and far.
fn everywhere() -> Result<String, String> {
    let listener = Listener::default();
    let heard: Vec<(f32, f32)> = (0..8)
        .map(|turn| {
            let way = bevy::math::Quat::from_rotation_z(turn as f32 * 0.8) * Vec3::X;
            let emitter = Emitter {
                at: way * 10.0f32.powi(turn),
                entity: None,
                falloff: Falloff::Everywhere,
            };
            audio::spatial::gains(&listener, &emitter)
        })
        .collect();
    let share = audio::spatial::EAR_SHARE;
    check(
        heard.iter().all(|ears| *ears == (share, share)),
        format!("left and right {heard:?}"),
    )
}

/// A voice that comes round a corner is left behind: out of its earshot, the
/// listener walks to the place that it was heard from. Then one of the
/// listener's own that began behind a wall, as another character's.
fn left_behind() -> Result<String, String> {
    const WHO: u32 = 7;
    let corner = Vec3::new(0.0, 300.0, 0.0);
    let start = |wall: f32, heard_at: Option<Vec3>| -> Result<Mixer, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.advance(0.0);
        let mut voice = placed(2000, NEAR, wall)?;
        voice.emitter.entity = Some(WHO);
        voice.channel = Channel::Voice;
        voice.follows = true;
        voice.heard_at = heard_at;
        mixer.play_at(0.0, voice);
        Ok(mixer)
    };
    let mut mixer = start(1.0, Some(corner))?;
    let round = level(&run(&mut mixer, 200.0), 50, 200);
    mixer.place(WHO, NEAR * 1000.0);
    run(&mut mixer, 100.0);
    mixer.listen(Listener {
        origin: corner,
        ..Listener::default()
    });
    let left = level(&run(&mut mixer, 200.0), 50, 200);
    mixer.place(WHO, corner + NEAR);
    let back = level(&run(&mut mixer, 200.0), 50, 200);

    let own = |wall: f32| -> Result<f32, String> {
        let mut mixer = start(wall, None)?;
        run(&mut mixer, 100.0);
        mixer.listen(Listener {
            entity: Some(WHO),
            ..Listener::default()
        });
        Ok(level(&run(&mut mixer, 200.0), 50, 200))
    };
    let own = own(1.0)? / own(0.0)?;
    check(
        round > 0.0 && left < round * 1e-3 && back > round * 0.3 && (own - 1.0).abs() < 0.01,
        format!(
            "round the corner {round:.4}, at the corner once it has gone {left:.4}, back beside \
             the listener {back:.4}; the listener's own is {own:.2} as loud as without a wall"
        ),
    )
}
