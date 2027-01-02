//! The probes of where sounds are heard from (`kjk sim probes`): a sound of
//! its own for each holder of a loop (group "own loops"), and the placing for
//! headphones (group "headphones", `audio::ears`). Everything is made here,
//! with no install.

use audio::{CAPTURE_RATE, Clip, Emitter, Falloff, Holder, Listener, Mixer, Output, Sound};
use bevy::math::{Quat, Vec3};
use sim::probe::{Checks, check};

use super::echo_probes::{HANGAR, clip, holder, jump, level, noise, run};
use super::wall_probes::{NEAR, bands, near, placed};
use super::walls::{Held, Walls};

pub fn own_loop_probes() -> Checks {
    vec![
        ("two hums are heard on their own sides", sides()),
        (
            "a loop's only holder plays on, whoever holds it",
            only_holder(),
        ),
        ("of forty holders sixteen play alone", forty()),
        ("a holder's change of sound does not click", taking_turns()),
        ("a crowd is no louder than one at full", crowd()),
        ("each loop keeps its number", numbers()),
    ]
}

pub fn headphone_probes() -> Checks {
    vec![
        ("ahead and behind differ", ahead_and_behind()),
        ("above and below differ", above_and_below()),
        ("the far ear hears later and duller", far_ear()),
        ("a turn does not click", turning()),
        ("a scene is as loud as with speakers", as_loud()),
        ("in the middle of the head nothing changes", in_the_head()),
        ("what has no place stays the same to the bit", no_place()),
        ("switching on and off does not click", switching()),
        ("the echo is the same", echo()),
        ("those without a sound of their own keep their side", rest()),
        (
            "automatic goes by the sound device",
            audio::probes::worn_device(),
        ),
    ]
}

/// The listener of these probes looks along -X, with +Y to the right.
const AHEAD: Vec3 = Vec3::NEG_X;
const RIGHT: Vec3 = Vec3::Y;

/// `mix` as its left and its right ear.
fn ears(mix: &[f32]) -> [Vec<f32>; 2] {
    [0, 1].map(|ear| mix.iter().skip(ear).step_by(2).copied().collect())
}

fn loud(ear: &[f32]) -> f32 {
    let power: f64 = ear.iter().map(|sample| f64::from(*sample).powi(2)).sum();
    (power / ear.len().max(1) as f64).sqrt() as f32
}

/// How much louder `a` is than `b` (dB).
fn over(a: f32, b: f32) -> f32 {
    20.0 * (a / b).log10()
}

/// How alike the two ears are: 1 the same, 0 nothing alike.
fn alike(mix: &[f32]) -> f32 {
    let [left, right] = ears(mix);
    let both: f64 = (left.iter().zip(&right))
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum();
    (both / left.len() as f64) as f32 / (loud(&left) * loud(&right))
}

/// `hum` held for `ms` by what `holders` says at each step of 16 ms.
fn held(mixer: &mut Mixer, hum: &Clip, ms: u32, holders: impl Fn(u32) -> Vec<Holder>) -> Vec<f32> {
    let begin = mixer.clock().unwrap_or(0.0);
    (1..=ms / 16)
        .flat_map(|step| {
            for holder in holders(step) {
                mixer.hold("hum", hum, holder);
            }
            mixer.advance(begin + f64::from(step) * 16.0)
        })
        .collect()
}

fn silent_mixer() -> Result<Mixer, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    Ok(mixer)
}

fn hums(id: u64, at: Vec3, gain: f32) -> Holder {
    Holder {
        id,
        at,
        falloff: Falloff::Normal,
        ..holder(gain)
    }
}

/// The same hum on the left and on the right: two sounds, each in its ear.
fn sides() -> Result<String, String> {
    let hum = clip(noise(900))?;
    let mut mixer = silent_mixer()?;
    let both = held(&mut mixer, &hum, 1000, |_| {
        vec![hums(1, RIGHT * 100.0, 0.5), hums(2, RIGHT * -100.0, 0.5)]
    });
    let sounds = mixer.voices().1;
    let [left, right] = ears(&both);
    let (alike, louder) = (alike(&both), over(loud(&left), loud(&right)));
    check(
        sounds == 2 && alike.abs() < 0.1 && louder.abs() < 1.0,
        format!("{sounds} sounds, the ears {alike:.2} alike, the left {louder:.1} dB louder"),
    )
}

/// A loop with one holder, who is another each frame: the same to the bit as
/// with one who stays.
fn only_holder() -> Result<String, String> {
    let hum = clip(noise(900))?;
    let of = |changes: bool| -> Result<Vec<f32>, String> {
        Ok(held(&mut silent_mixer()?, &hum, 1000, |step| {
            let id = if changes { u64::from(step) } else { 1 };
            vec![hums(id, NEAR, 0.5)]
        }))
    };
    let (stays, changes) = (of(false)?, of(true)?);
    let differ = (stays.iter().zip(&changes))
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    check(
        differ == 0 && level(&stays, 0, 900) > 0.01,
        format!("{differ} of {} samples differ", stays.len()),
    )
}

/// Forty holders in a ring, further off one after another.
fn ring(gain: f32) -> Vec<Holder> {
    (0..40)
        .map(|n| {
            let way = Quat::from_rotation_z(n as f32 * 0.7) * AHEAD;
            hums(n, way * (300.0 + n as f32 * 20.0), gain)
        })
        .collect()
}

fn forty() -> Result<String, String> {
    let hum = clip(noise(900))?;
    let mut mixer = silent_mixer()?;
    held(&mut mixer, &hum, 200, |_| ring(0.05));
    let sounds = mixer.voices().1;
    // Out of earshot, but for one.
    held(&mut mixer, &hum, 200, |_| {
        let mut ring = ring(0.05);
        for holder in &mut ring[1..] {
            holder.at *= 100.0;
        }
        ring
    });
    let heard = mixer.voices().1;
    check(
        sounds == 17 && heard == 1,
        format!("{sounds} sounds for forty in earshot, {heard} with thirty-nine out of it"),
    )
}

/// The furthest of forty comes near and goes again: it gets a sound of its
/// own and loses it.
fn taking_turns() -> Result<String, String> {
    let hum = clip((0..CAPTURE_RATE).map(|at| {
        // A steady tone, in which a click shows.
        (at as f32 * std::f32::consts::TAU * 200.0 / CAPTURE_RATE as f32).sin()
    }))?;
    let of = |moves: bool| -> Result<Vec<f32>, String> {
        Ok(held(&mut silent_mixer()?, &hum, 1600, |step| {
            let mut ring = ring(0.02);
            if moves && (40..70).contains(&step) {
                ring[39].at = AHEAD * 100.0;
            }
            ring
        }))
    };
    let (still, moves) = (jump(&of(false)?), jump(&of(true)?));
    check(
        moves < still * 1.6,
        format!("steps of at most {moves:.4}, {still:.4} with nobody moving"),
    )
}

/// Forty close by at full volume, next to one alone.
fn crowd() -> Result<String, String> {
    let hum = clip(noise(900))?;
    let of = |many: u64| -> Result<f32, String> {
        let mix = held(&mut silent_mixer()?, &hum, 1000, |_| {
            (0..many).map(|n| hums(n, RIGHT * 100.0, 1.0)).collect()
        });
        Ok(loud(&ears(&mix)[1][CAPTURE_RATE as usize / 4..]))
    };
    let (one, all) = (of(1)?, of(40)?);
    let louder = over(all, one);
    check(
        louder.abs() < 1.5,
        format!("forty are {louder:.1} dB louder than one"),
    )
}

/// Two with one hum pass each other, and one of them jumps 50 m; a third, whose
/// loop nobody names, walks by.
fn numbers() -> Result<String, String> {
    let mut walls = Walls::default();
    let mut seen = std::collections::BTreeSet::new();
    for frame in 0..60 {
        let along = frame as f32 * 0.1;
        let jumped = if frame < 40 { 0.0 } else { 50.0 };
        let held = [
            (Some(5), [along, 0.0, 1.0]),
            (Some(6), [6.0 - along + jumped, 0.1, 1.0]),
            (None, [along, 3.0, 1.0]),
        ]
        .map(|(who, at)| Held {
            name: "hum",
            who,
            own: false,
            place: near(at),
            heard: true,
        });
        let numbered = walls
            .step(None, (f64::from(frame) * 16.0, false), &[], &held)
            .1;
        seen.insert(numbered.into_iter().map(|(id, _)| id).collect::<Vec<_>>());
    }
    check(
        seen.len() == 1 && seen.iter().flatten().collect::<Vec<_>>().len() == 3,
        format!("numbered {seen:?}"),
    )
}

/// The mix of `sound` for `ms` in the open.
fn heard(sound: Sound, headphones: bool, ms: f64) -> Result<Vec<f32>, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.set_headphones(headphones);
    mixer.advance(0.0);
    mixer.play_at(0.0, sound);
    Ok(run(&mut mixer, ms))
}

/// How loud the left ear is round `hz` (a third of an octave and more), in dB.
fn round(mix: &[f32], hz: f32) -> f32 {
    // Two filters that ring at `hz`, one after the other.
    let turn = std::f32::consts::TAU * hz / CAPTURE_RATE as f32;
    let (keeps, middle) = (0.97f32, turn.cos());
    let mut past = [[0.0f32; 2]; 2];
    let mut power = 0.0f64;
    for sample in mix.iter().step_by(2) {
        let mut sound = *sample;
        for [last, before] in &mut past {
            let out =
                sound * (1.0 - keeps) + 2.0 * keeps * middle * *last - keeps * keeps * *before;
            (*last, *before) = (out, *last);
            sound = out;
        }
        power += f64::from(sound).powi(2);
    }
    10.0 * power.log10() as f32
}

/// Noise from two places: how much louder the first is round each of `at`.
fn compared(places: [Vec3; 2], headphones: bool, at: &[f32]) -> Result<Vec<f32>, String> {
    let [first, second] = places.map(|at| heard(placed(1000, at, 0.0)?, headphones, 1000.0));
    let (first, second) = (first?, second?);
    Ok((at.iter())
        .map(|hz| round(&first, *hz) - round(&second, *hz))
        .collect())
}

fn ahead_and_behind() -> Result<String, String> {
    let places = [AHEAD * 100.0, AHEAD * -100.0];
    let at = [1000.0, 4000.0];
    let (speakers, headphones) = (compared(places, false, &at)?, compared(places, true, &at)?);
    check(
        speakers.iter().all(|louder| louder.abs() < 0.01)
            && headphones[1] > 4.0
            && headphones[0] < -1.0,
        format!(
            "ahead against behind at 1 and 4 kHz: {headphones:.1?} dB with headphones, \
             {speakers:.1?} with speakers"
        ),
    )
}

fn above_and_below() -> Result<String, String> {
    let level = AHEAD * 100.0;
    let up = |degrees: f32| Quat::from_axis_angle(RIGHT, degrees.to_radians()) * level;
    let at = [6000.0, 8000.0];
    let above = compared([up(60.0), level], true, &at)?;
    let below = compared([up(-40.0), level], true, &at)?;
    // The first turn is up, or the probe would have them the wrong way round.
    let right_way = up(60.0).z > 0.0;
    check(
        right_way && above[1] > 6.0 && below[1] > 3.0 && below[0] < -2.0,
        format!("against level, at 6 and 8 kHz: above {above:.1?} dB, below {below:.1?} dB"),
    )
}

/// Noise straight to the left.
fn far_ear() -> Result<String, String> {
    let mix = heard(placed(1000, RIGHT * -100.0, 0.0)?, true, 1000.0)?;
    let [left, right] = ears(&mix);
    let most = (CAPTURE_RATE / 500) as usize;
    let fit = |late: usize| -> f64 {
        (left.iter().zip(&right[late..]))
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum()
    };
    let late = (0..most)
        .max_by(|a, b| fit(*a).total_cmp(&fit(*b)))
        .unwrap_or(0) as f32
        / CAPTURE_RATE as f32
        * 1000.0;
    // Each ear put on the left, where `bands` listens.
    let of = |ear: &[f32]| {
        bands(
            &ear.iter().flat_map(|s| [*s, 0.0]).collect::<Vec<_>>(),
            200.0,
            4000.0,
        )
    };
    let ((low, high), (far_low, far_high)) = (of(&left), of(&right));
    let set = audio::late_by(Vec3::NEG_X);
    let set = (set[1] - set[0]) * 1000.0;
    check(
        (0.55..0.72).contains(&late)
            && (0.6..0.7).contains(&set)
            && (low - far_low).abs() < 3.0
            && high - far_high > 10.0,
        format!(
            "{late:.2} ms later (set to {set:.2}), its low sounds {:.1} dB quieter, its high \
             ones {:.1} dB",
            low - far_low,
            high - far_high
        ),
    )
}

/// The clip of a steady tone.
fn tone(hz: f32) -> Result<Clip, String> {
    let turn = std::f32::consts::TAU * hz / CAPTURE_RATE as f32;
    clip((0..CAPTURE_RATE * 2).map(|at| (at as f32 * turn).sin() * 0.5))
}

/// The listener turns once round in a second, and nods, 60 frames a second.
fn turning() -> Result<String, String> {
    let of = |turns: bool| -> Result<f32, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_headphones(true);
        mixer.advance(0.0);
        mixer.play_at(
            0.0,
            Sound {
                clip: tone(500.0)?,
                ..placed(10, NEAR, 0.0)?
            },
        );
        let mut most = 0.0f32;
        let mut mix = Vec::new();
        for frame in 1..=90 {
            let seconds = frame as f32 / 60.0;
            let along = if turns {
                seconds * std::f32::consts::TAU
            } else {
                1.6
            };
            let head = Quat::from_rotation_z(along) * Quat::from_rotation_y((along * 2.0).sin());
            mixer.listen(Listener {
                right: head * Vec3::Y,
                up: head * Vec3::Z,
                ..Listener::default()
            });
            mix.extend(mixer.advance(f64::from(seconds) * 1000.0));
        }
        for ear in ears(&mix[CAPTURE_RATE as usize / 5..]) {
            let step = (ear.windows(2)).map(|pair| (pair[1] - pair[0]).abs());
            let loudest = ear
                .iter()
                .fold(0.0f32, |most, sample| most.max(sample.abs()));
            most = most.max(step.fold(0.0, f32::max) / loudest);
        }
        Ok(most)
    };
    let (still, turns) = (of(false)?, of(true)?);
    check(
        turns < still * 1.3,
        format!(
            "steps {:.2} times those of the tone heard still",
            turns / still
        ),
    )
}

/// Noise from twelve sides, one after another.
fn as_loud() -> Result<String, String> {
    let of = |headphones: bool| -> Result<f32, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_headphones(headphones);
        mixer.advance(0.0);
        for n in 0..12 {
            let way = Quat::from_rotation_z(n as f32 * std::f32::consts::FRAC_PI_6) * AHEAD;
            mixer.play_at(f64::from(n) * 200.0, placed(200, way * 100.0, 0.0)?);
        }
        Ok(level(&run(&mut mixer, 2400.0), 0, 2400))
    };
    let louder = over(of(true)?, of(false)?);
    check(
        louder.abs() < 2.0,
        format!("{louder:.1} dB louder with headphones"),
    )
}

/// A hum at the camera, as the player's own saber's is.
fn in_the_head() -> Result<String, String> {
    let of = |headphones: bool| heard(placed(1000, Vec3::ZERO, 0.0)?, headphones, 1000.0);
    let (speakers, headphones) = (of(false)?, of(true)?);
    let [left, right] = ears(&headphones);
    let differ =
        [250.0, 1000.0, 4000.0, 8000.0].map(|hz| round(&headphones, hz) - round(&speakers, hz));
    check(
        left == right && differ.iter().all(|differ| differ.abs() < 0.3),
        format!("250 Hz to 8 kHz {differ:.2?} dB from speakers"),
    )
}

/// The player's own sounds, those heard alike everywhere, and a menu's.
fn no_place() -> Result<String, String> {
    let of = |headphones: bool| -> Result<Vec<f32>, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_headphones(headphones);
        mixer.listen(Listener {
            entity: Some(1),
            ..Listener::default()
        });
        mixer.advance(0.0);
        let near = placed(300, RIGHT * 100.0, 0.0)?;
        let falloffs = [
            Falloff::Normal,
            Falloff::Everywhere,
            Falloff::Unplaced,
            Falloff::Range {
                near: 10.0,
                far: 500.0,
                placed: false,
            },
        ];
        for (n, falloff) in falloffs.into_iter().enumerate() {
            let emitter = Emitter {
                falloff,
                entity: Some(if n == 0 { 1 } else { 2 }),
                ..near.emitter
            };
            mixer.play_at(
                n as f64 * 320.0,
                Sound {
                    emitter,
                    ..near.clone()
                },
            );
        }
        mixer.play_now(Sound {
            emitter: Emitter {
                falloff: Falloff::Unplaced,
                ..near.emitter
            },
            ..near
        });
        Ok(run(&mut mixer, 1300.0))
    };
    let (speakers, headphones) = (of(false)?, of(true)?);
    let differ = (speakers.iter().zip(&headphones))
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    check(
        differ == 0 && level(&speakers, 0, 1200) > 0.01,
        format!("{differ} of {} samples differ", speakers.len()),
    )
}

/// The setting changed every fifth of a second while a tone plays.
fn switching() -> Result<String, String> {
    let of = |switches: bool, headphones: bool| -> Result<f32, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_headphones(headphones);
        mixer.advance(0.0);
        let at = (AHEAD + RIGHT) * 70.0;
        mixer.play_at(
            0.0,
            Sound {
                clip: tone(300.0)?,
                ..placed(10, at, 0.0)?
            },
        );
        let mut mix = Vec::new();
        for turn in 0..6 {
            if switches {
                mixer.set_headphones(turn % 2 == 0);
            }
            mix.extend(run(&mut mixer, 208.0));
        }
        // Past the tone's own start.
        Ok(jump(&mix[CAPTURE_RATE as usize / 5..]))
    };
    let still = of(false, false)?.max(of(false, true)?);
    let switched = of(true, false)?;
    check(
        switched < still * 1.5,
        format!("steps {:.2} times those with no change", switched / still),
    )
}

/// What a hangar gives back of a burst ahead.
fn echo() -> Result<String, String> {
    let of = |headphones: bool| -> Result<f32, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_headphones(headphones);
        mixer.set_echo(1.0);
        mixer.set_room(HANGAR);
        mixer.advance(0.0);
        mixer.advance(1000.0);
        mixer.play_at(1000.0, placed(20, AHEAD * 100.0, 0.0)?);
        Ok(level(&run(&mut mixer, 1000.0), 150, 1000))
    };
    let louder = over(of(true)?, of(false)?);
    check(
        louder.abs() < 0.3,
        format!("{louder:.1} dB louder with headphones"),
    )
}

/// Sixteen holders ahead and four more on the right: the four share a sound,
/// which has no one place for the ears and is heard from the right.
fn rest() -> Result<String, String> {
    let hum = clip(noise(900))?;
    let mut mixer = silent_mixer()?;
    mixer.set_headphones(true);
    let mix = held(&mut mixer, &hum, 1000, |_| {
        (0..20)
            .map(|n| match n {
                0..16 => hums(n, AHEAD * 100.0, 0.02),
                _ => hums(n, RIGHT * 100.0, 0.018),
            })
            .collect()
    });
    let sounds = mixer.voices().1;
    let [left, right] = ears(&mix);
    let louder = over(loud(&right), loud(&left));
    check(
        sounds == 17 && louder > 1.0,
        format!("{sounds} sounds, the right ear {louder:.1} dB louder"),
    )
}
