//! The probes of the rooms' echo (`kjk sim probes`, group "room echo"): what
//! `audio::room` gives back, how the mixer uses it, and which room is heard.
//! Everything is made here, with no install.

use audio::room::{self, DRY, KINDS};
use audio::{
    Bed, Bus, CAPTURE_RATE, Channel, Clip, Emitter, Falloff, Holder, HullWay, Mixer, Output, Sound,
    Way,
};
use bevy::math::Vec3;
use bevy::prelude::*;
use script_ncs::vm::ObjectId;
use sim::Seat;
use sim::probe::{Checks, check};
use sim::script::dialogue::Conversation;

use super::{HeardBy, HeardRoom, find_ear, find_room, room_spot};
use crate::scene::{ControlledAt, game_to_bevy, set_primary_scene_world};
use crate::sim_host::PresentedSnapshot;
use crate::viewer::{LoadedScene, RoomView};

/// Rows of `soundeax.2da`.
const PADDED: u8 = 1;
pub(super) const HANGAR: u8 = 10;
const BATHROOM: u8 = 3;
const STONE_CORRIDOR: u8 = 13;
const SEWER: u8 = 21;

pub fn probes() -> Checks {
    vec![
        ("a click rings in a hangar and not in the open", tails()),
        ("every kind dies away in its own time", decays()),
        ("no kind grows louder under a long noise", steady()),
        ("small rooms do not ring at single pitches", pitches()),
        ("a menu's sound never echoes", menus()),
        ("music never echoes, a sound object's bed does", beds()),
        ("a voice echoes less than a step", voices()),
        ("without an echo the mix is the same to the bit", off()),
        ("the effects slider turns the echo down too", slider()),
        ("the last room rings out behind the listener", leaving()),
        ("three rooms in a quarter of a second", hurrying()),
        ("a reset puts the echo out", reset()),
        ("a loop goes on when the echo is turned on", loops()),
        (
            "the heard room is the character's, and stays over a gap",
            heard(),
        ),
        ("the character hears, but for a conversation", hears()),
    ]
}

/// A mono clip of `samples` at the mix's own rate.
pub(super) fn clip(samples: impl Iterator<Item = f32>) -> Result<Clip, String> {
    let data: Vec<u8> = samples
        .flat_map(|sample| ((sample * 32_000.0) as i16).to_le_bytes())
        .collect();
    let size = u32::try_from(data.len()).map_err(|error| error.to_string())?;
    let wav = [
        b"RIFF".as_slice(),
        &(36 + size).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &1u16.to_le_bytes(),
        &CAPTURE_RATE.to_le_bytes(),
        &(CAPTURE_RATE * 2).to_le_bytes(),
        &2u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &size.to_le_bytes(),
        &data,
    ]
    .concat();
    Clip::decode(&wav)
}

/// Noise of `ms`, the same each time.
pub(super) fn noise(ms: u32) -> impl Iterator<Item = f32> {
    let mut state = 0x2545_f491u32;
    (0..CAPTURE_RATE * ms / 1000).map(move |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state as f32 / u32::MAX as f32 - 0.5) * 0.8
    })
}

/// A short burst, heard alike everywhere.
fn burst() -> Result<Sound, String> {
    sound(clip(noise(5))?)
}

pub(super) fn sound(clip: Clip) -> Result<Sound, String> {
    Ok(Sound {
        clip,
        emitter: Emitter {
            at: Vec3::ZERO,
            entity: None,
            falloff: Falloff::Everywhere,
        },
        channel: Channel::Auto,
        follows: false,
        gain: 1.0,
        rate: 1.0,
        wall: 0.0,
        heard_at: None,
        core: Vec3::ZERO,
        hull: HullWay::Direct,
    })
}

/// A loop heard alike everywhere, at `gain`.
pub(super) fn holder(gain: f32) -> Holder {
    Holder {
        id: 0,
        at: Vec3::ZERO,
        falloff: Falloff::Everywhere,
        gain,
        rate: 1.0,
        wall: 0.0,
        heard_at: None,
        hull: HullWay::Direct,
    }
}

/// A mixer whose listener has stood in a room of `kind` for a while.
fn mixer(kind: u8, echo: f32) -> Result<Mixer, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.set_echo(echo);
    mixer.set_room(kind);
    mixer.advance(0.0);
    mixer.advance(1000.0);
    Ok(mixer)
}

/// The mix in steps of a frame, from the mixer's clock on.
pub(super) fn run(mixer: &mut Mixer, ms: f64) -> Vec<f32> {
    let begin = mixer.clock().unwrap_or(0.0);
    let steps = (ms / 16.0).ceil() as u32;
    (1..=steps)
        .flat_map(|step| mixer.advance(begin + (f64::from(step) * 16.0).min(ms)))
        .collect()
}

/// How loud `mix` is from `from` to `to` (ms): the root of its mean square.
pub(super) fn level(mix: &[f32], from: u32, to: u32) -> f32 {
    let at = |ms: u32| ((CAPTURE_RATE * ms / 1000 * 2) as usize).min(mix.len());
    let part = &mix[at(from)..at(to)];
    let power: f64 = part.iter().map(|sample| f64::from(*sample).powi(2)).sum();
    (power / part.len().max(1) as f64).sqrt() as f32
}

/// The mix of one burst in a room of `kind`.
fn burst_in(kind: u8, echo: f32, ms: f64) -> Result<Vec<f32>, String> {
    let mut mixer = mixer(kind, echo)?;
    mixer.play_at(1000.0, burst()?);
    Ok(run(&mut mixer, ms))
}

/// What is left of a burst 0.4 to 1.2 s after it, next to the burst alone.
fn tails() -> Result<String, String> {
    let burst = level(&burst_in(DRY, 1.0, 1200.0)?, 0, 1200);
    let tail = |kind: u8| -> Result<f32, String> {
        let left = level(&burst_in(kind, 1.0, 1200.0)?, 400, 1200);
        Ok(20.0 * (left / burst).log10())
    };
    let (hangar, padded, open) = (tail(HANGAR)?, tail(PADDED)?, tail(DRY)?);
    check(
        hangar > -30.0 && padded < -90.0 && open == f32::NEG_INFINITY,
        format!("hangar {hangar:.1} dB, padded cell {padded:.1} dB, no echo {open} dB"),
    )
}

/// Each kind's time to -60 dB, from how fast its low sounds fall from -5 to
/// -25 dB, is within a quarter of what it is set to, or within 0.05 s for the
/// shortest.
fn decays() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut shown = Vec::new();
    for (kind, set) in KINDS.iter().enumerate() {
        if set.level == 0.0 {
            continue;
        }
        let mix = burst_in(kind as u8, 1.0, f64::from(set.decay) * 1000.0 + 500.0)?;
        // The low part of the left ear, after the burst itself.
        let part = 1.0 - (-std::f32::consts::TAU * 800.0 / CAPTURE_RATE as f32).exp();
        let (mut low, mut lower) = (0.0f32, 0.0f32);
        let mut left: Vec<f64> = (mix.iter().step_by(2).copied())
            .map(|sample| {
                low += part * (sample - low);
                lower += part * (low - lower);
                f64::from(lower).powi(2)
            })
            .skip((CAPTURE_RATE / 100) as usize)
            .collect();
        let mut sum = 0.0;
        for power in left.iter_mut().rev() {
            sum += *power;
            *power = sum;
        }
        let whole = left.first().copied().unwrap_or(0.0);
        let falls = |db: f64| {
            let to = whole * 10f64.powf(db / 10.0);
            left.partition_point(|power| *power > to) as f32 / CAPTURE_RATE as f32
        };
        let decay = (falls(-25.0) - falls(-5.0)) * 3.0;
        shown.push(format!("{} {decay:.2} s", room::name(kind as u8)));
        if whole == 0.0 || (decay - set.decay).abs() > (set.decay * 0.25).max(0.05) {
            wrong.push(format!(
                "{} takes {decay:.2} s, set to {:.2}",
                room::name(kind as u8),
                set.decay
            ));
        }
    }
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => shown.join(", "),
            false => wrong.join(", "),
        },
    )
}

/// Three seconds of noise in every kind of room, at the loudest echo the
/// options have: the last second is no louder than the one before by more
/// than a tenth.
fn steady() -> Result<String, String> {
    let long = sound(clip(noise(3000))?)?;
    let mut worst = (0.0f32, "");
    for kind in 0..KINDS.len() as u8 {
        let mut mixer = mixer(kind, 1.6)?;
        mixer.play_at(1000.0, long.clone());
        let mix = run(&mut mixer, 3000.0);
        let grows = level(&mix, 2000, 2900) / level(&mix, 1000, 2000);
        if !grows.is_finite() {
            return Err(format!("{} gave no sound", room::name(kind)));
        }
        if grows > worst.0 {
            worst = (grows, room::name(kind));
        }
    }
    check(
        worst.0 < 1.1,
        format!(
            "the most is {} at {:.3} of the second before",
            worst.1, worst.0
        ),
    )
}

/// The echo of a click in the small rooms that echo long, next to noise that
/// dies away alike: how far its loudness from pitch to pitch (400 to 4000 Hz)
/// strays from that of the pitches round it. Noise strays by 5.7 dB. A sewer
/// pipe whose lines had no filters strayed by 14.5 dB and rang like metal.
fn pitches() -> Result<String, String> {
    const STEP_HZ: f32 = 4.0;
    let mut shown = Vec::new();
    let mut worst = 0.0f32;
    for kind in [BATHROOM, STONE_CORRIDOR, SEWER] {
        let mut mixer = mixer(kind, 1.0)?;
        let click = (0..64).map(|at| if at == 0 { 1.0 } else { 0.0 });
        mixer.play_at(1000.0, sound(clip(click)?)?);
        let mix = run(&mut mixer, 900.0);
        let left: Vec<f32> = (mix.iter().step_by(2).copied())
            .skip((CAPTURE_RATE * 150 / 1000) as usize)
            .take(32_768)
            .collect();
        let power = |hz: f32| -> f32 {
            let turn = std::f32::consts::TAU * hz / CAPTURE_RATE as f32;
            let (mut last, mut before) = (0.0f64, 0.0f64);
            for (at, sample) in left.iter().enumerate() {
                let window = (std::f32::consts::PI * at as f32 / left.len() as f32).sin();
                let next = f64::from(sample * window * window) + 2.0 * f64::from(turn).cos() * last
                    - before;
                (before, last) = (last, next);
            }
            (last * last + before * before - 2.0 * f64::from(turn).cos() * last * before) as f32
        };
        let powers: Vec<f32> = (0..=900)
            .map(|step| power(400.0 + STEP_HZ * step as f32))
            .collect();
        let round = (150.0 / STEP_HZ) as usize;
        let strays: Vec<f32> = (powers.iter().enumerate())
            .map(|(at, power)| {
                let near = &powers[at.saturating_sub(round)..(at + round).min(powers.len())];
                10.0 * (power * near.len() as f32 / near.iter().sum::<f32>()).log10()
            })
            .collect();
        let mean = strays.iter().sum::<f32>() / strays.len() as f32;
        let stray = strays.iter().map(|by| (by - mean).powi(2)).sum::<f32>();
        let stray = (stray / strays.len() as f32).sqrt();
        shown.push(format!("{} {stray:.1} dB", room::name(kind)));
        worst = worst.max(stray);
    }
    check(worst < 9.0, shown.join(", "))
}

fn menus() -> Result<String, String> {
    let mut mixer = mixer(HANGAR, 1.0)?;
    mixer.play_now(burst()?);
    let tail = level(&run(&mut mixer, 1200.0), 100, 1200);
    check(tail == 0.0, format!("0.1 to 1.2 s after it: {tail}"))
}

fn beds() -> Result<String, String> {
    let tail = |bus: Bus, echoes: bool| -> Result<f32, String> {
        let mut mixer = mixer(HANGAR, 1.0)?;
        let samples: Vec<u8> = (noise(20))
            .flat_map(|sample| ((sample * 32_000.0) as i16).to_le_bytes())
            .collect();
        let size = samples.len() as u32;
        let wav = [
            b"RIFF".as_slice(),
            &(36 + size).to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &1u16.to_le_bytes(),
            &1u16.to_le_bytes(),
            &CAPTURE_RATE.to_le_bytes(),
            &(CAPTURE_RATE * 2).to_le_bytes(),
            &2u16.to_le_bytes(),
            &16u16.to_le_bytes(),
            b"data",
            &size.to_le_bytes(),
            &samples,
        ]
        .concat();
        let stream = audio::Stream::kotor(&wav)?;
        let bed = Bed {
            bus,
            gain: 1.0,
            looping: false,
            fade: 0.0,
            way: echoes.then_some(Way::OPEN),
            at: None,
        };
        let mut mix = Vec::new();
        for step in 1..=60 {
            mixer.bed("bed".into(), stream.clone(), bed);
            mix.extend(mixer.advance(1000.0 + f64::from(step) * 20.0));
        }
        Ok(level(&mix, 300, 1200))
    };
    let (music, ambience) = (tail(Bus::Music, false)?, tail(Bus::Effects, false)?);
    let object = tail(Bus::Effects, true)?;
    check(
        music == 0.0 && ambience == 0.0 && object > 1e-3,
        format!("0.3 to 1.2 s after: music {music}, ambience {ambience}, sound object {object:.5}"),
    )
}

fn voices() -> Result<String, String> {
    let tail = |channel: Channel| -> Result<f32, String> {
        let mut mixer = mixer(HANGAR, 1.0)?;
        mixer.play_at(
            1000.0,
            Sound {
                channel,
                ..burst()?
            },
        );
        Ok(level(&run(&mut mixer, 1200.0), 200, 1200))
    };
    let share = tail(Channel::Voice)? / tail(Channel::Body)?;
    check(
        (share - 0.5).abs() < 0.02,
        format!("a voice's echo is {share:.3} of a step's"),
    )
}

/// A scene of everything at once, with the echo off: in a hangar, and in a
/// mixer that was never told of a room.
fn off() -> Result<String, String> {
    let scene = |hangar: bool| -> Result<Vec<f32>, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        if hangar {
            mixer.set_echo(0.0);
            mixer.set_room(HANGAR);
        }
        let long = sound(clip(noise(400))?)?;
        let mut mix = mixer.advance(0.0);
        for step in 0..60u32 {
            let ms = f64::from(step) * 16.0;
            if step % 7 == 0 {
                mixer.play_at(ms + 3.0, long.clone());
                mixer.play_now(burst()?);
            }
            if step % 11 == 0 {
                mixer.play_at(
                    ms,
                    Sound {
                        channel: Channel::Voice,
                        gain: 0.7,
                        ..long.clone()
                    },
                );
            }
            mixer.hold("loop", &long.clip, holder(0.4));
            mix.extend(mixer.advance(ms));
        }
        Ok(mix)
    };
    let (hangar, plain) = (scene(true)?, scene(false)?);
    let differ = (hangar.iter().zip(&plain))
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    check(
        differ == 0 && hangar.len() == plain.len() && level(&plain, 0, 900) > 0.01,
        format!("{differ} of {} samples differ", plain.len()),
    )
}

fn slider() -> Result<String, String> {
    let tail = |volume: f32| -> Result<f32, String> {
        let mut mixer = mixer(HANGAR, 1.0)?;
        mixer.set_volume(Bus::Effects, volume);
        run(&mut mixer, 200.0);
        mixer.play_at(1200.0, burst()?);
        Ok(level(&run(&mut mixer, 1200.0), 200, 1200))
    };
    let (full, half, none) = (tail(1.0)?, tail(0.5)?, tail(0.0)?);
    check(
        (half / full - 0.5).abs() < 0.02 && none == 0.0,
        format!(
            "the echo at half is {:.3} of full, at nothing {none}",
            half / full
        ),
    )
}

/// The largest step from one sample to the next in one ear.
pub(super) fn jump(mix: &[f32]) -> f32 {
    (mix.iter().zip(mix.iter().skip(2)))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

/// A burst in a hangar, and 0.3 s later the listener is where nothing
/// echoes: the hangar still rings, as long as it would have, with no click.
fn leaving() -> Result<String, String> {
    let ring = |leaves: bool| -> Result<Vec<f32>, String> {
        let mut mixer = mixer(HANGAR, 1.0)?;
        mixer.play_at(1000.0, burst()?);
        run(&mut mixer, 300.0);
        if leaves {
            mixer.set_room(DRY);
        }
        Ok(run(&mut mixer, 1500.0))
    };
    let (left, stayed) = (ring(true)?, ring(false)?);
    let (loud, was) = (level(&left, 700, 1500), level(&stayed, 700, 1500));
    // What is made after the listener left does not ring there.
    let mut mixer = mixer(HANGAR, 1.0)?;
    mixer.set_room(DRY);
    run(&mut mixer, 500.0);
    mixer.play_at(1500.0, burst()?);
    let after = level(&run(&mut mixer, 1200.0), 200, 1200);
    check(
        (loud / was - 1.0).abs() < 0.02 && jump(&left) <= jump(&stayed) * 1.05 && after == 0.0,
        format!(
            "it rings at {:.3} of a stay's, steps {:.5} against {:.5}; a burst made after {after}",
            loud / was,
            jump(&left),
            jump(&stayed)
        ),
    )
}

/// A steady noise through three rooms in a quarter of a second: no step in
/// the mix is larger than one the noise makes in one room, and the last room
/// is the one heard.
fn hurrying() -> Result<String, String> {
    let play = |kinds: [u8; 3]| -> Result<Vec<f32>, String> {
        let mut mixer = mixer(kinds[0], 1.0)?;
        mixer.play_at(1000.0, sound(clip(noise(600))?)?);
        let mut mix = run(&mut mixer, 100.0);
        for kind in &kinds[1..] {
            mixer.set_room(*kind);
            mix.extend(run(&mut mixer, 80.0));
        }
        mix.extend(run(&mut mixer, 2000.0));
        Ok(mix)
    };
    // A cave, a hangar and a sewer pipe.
    let (rush, stay) = (play([8, HANGAR, SEWER])?, play([SEWER; 3])?);
    let share = level(&rush, 1500, 2000) / level(&stay, 1500, 2000);
    check(
        jump(&rush) < jump(&stay) * 1.2 && (0.6..1.6).contains(&share),
        format!(
            "steps {:.4} against {:.4} in one room; the last room rings at {share:.2} of a stay's",
            jump(&rush),
            jump(&stay)
        ),
    )
}

/// After a reset nothing of the last session rings, and the room echoes the
/// next one's sounds.
fn reset() -> Result<String, String> {
    let mut mixer = mixer(HANGAR, 1.0)?;
    mixer.play_at(1000.0, burst()?);
    run(&mut mixer, 200.0);
    mixer.reset();
    mixer.advance(0.0);
    let rest = level(&run(&mut mixer, 500.0), 100, 500);
    mixer.play_at(500.0, burst()?);
    let next = level(&run(&mut mixer, 1200.0), 200, 1200);
    let usual = level(&burst_in(HANGAR, 1.0, 1200.0)?, 200, 1200);
    check(
        rest == 0.0 && (next / usual - 1.0).abs() < 0.02,
        format!(
            "0.1 to 0.5 s after the reset {rest}; the next burst's echo is {:.3} of the usual",
            next / usual
        ),
    )
}

/// The echo turned on while a loop plays: the loop plays on, echoing.
fn loops() -> Result<String, String> {
    let hum = clip(noise(500))?;
    let mut mixer = mixer(HANGAR, 0.0)?;
    let hold = |mixer: &mut Mixer, from: u32, to: u32| -> Vec<f32> {
        (from..to)
            .flat_map(|step| {
                mixer.hold("hum", &hum, holder(0.5));
                mixer.advance(1000.0 + f64::from(step) * 16.0)
            })
            .collect()
    };
    let before = level(&hold(&mut mixer, 1, 30), 100, 400);
    mixer.set_echo(1.0);
    let during = level(&hold(&mut mixer, 30, 90), 300, 900);
    let playing = mixer.voices().1;
    // Let go: the hangar rings on.
    let tail = level(&run(&mut mixer, 900.0), 200, 900);
    check(
        playing == 1 && during > before && tail > 1e-3,
        format!("loops {playing}, level {before:.4} then {during:.4}, its echo after {tail:.5}"),
    )
}

/// Two floors with a gap between them, 10 m each: a hangar and a room
/// without an echo.
fn heard() -> Result<String, String> {
    let floor = |x: f32| {
        let at = |dx: f32, dy: f32| [x + dx, dy, 0.0];
        vec![
            [at(0.0, 0.0), at(10.0, 0.0), at(10.0, 10.0)],
            [at(0.0, 0.0), at(10.0, 10.0), at(0.0, 10.0)],
        ]
    };
    let room = |name: &str, x: f32| RoomView {
        name: name.into(),
        model: None,
        visible: Vec::new(),
        sees_all: true,
        floor: floor(x),
        floor_error: None,
    };
    let eye = |x: f32| Transform::from_translation(game_to_bevy() * Vec3::new(x, 5.0, 1.6));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::transform::TransformPlugin))
        .init_resource::<HeardBy>()
        .init_resource::<HeardRoom>()
        .add_systems(Last, find_room);
    let camera = (app.world_mut())
        .spawn((Camera3d::default(), eye(-5.0)))
        .id();
    set_primary_scene_world(
        app.world_mut(),
        Box::new(LoadedScene {
            rooms: vec![room("a", 0.0), room("b", 14.0)],
            acoustics: vec![HANGAR, DRY],
            ..default()
        }),
    );
    // Before the first room, in it, over the gap, in the second, in the gap
    // again: the camera alone, as in a viewer. Then a character on the same
    // way, whose camera stays in the first room.
    let way = [-5.0, 5.0, 12.0, 16.0, 12.0];
    let mut seen = |walks: bool| -> Vec<Option<(usize, u8)>> {
        app.insert_resource(HeardRoom::default());
        (way.into_iter())
            .map(|x| {
                let world = app.world_mut();
                let feet = walks.then_some(Vec3::new(x, 5.0, 0.0));
                world.insert_resource(ControlledAt(feet));
                (world.entity_mut(camera)).insert(eye(if walks { 5.0 } else { x }));
                app.update();
                app.world().resource::<HeardRoom>().0
            })
            .collect()
    };
    let (alone, walking) = (seen(false), seen(true));
    let (a, b) = (Some((0, HANGAR)), Some((1, DRY)));
    let (character, camera) = (Some(Vec3::X), Some(Vec3::Y));
    let films = [false, true].map(|films| room_spot(films, character, camera));
    check(
        alone == [None, a, a, b, b] && walking == alone && films == [character, camera],
        format!("camera alone {alone:?}, character {walking:?}, filmed {films:?}"),
    )
}

/// Whose ear the walls are looked for from: the character's in play, the
/// camera's in a conversation that holds it and in one that holds everybody,
/// the character's again in one between two others.
fn hears() -> Result<String, String> {
    let mut world = sim::SimWorld::new(
        sim::WorldConfig::one_seat(),
        sim::determinism::proving_ground(),
    )
    .map_err(|error| error.to_string())?;
    let snapshot = world.snapshot();
    let body = snapshot.body(Seat(0)).ok_or("no character")?.id;
    let feet = Vec3::new(3.0, 4.0, 1.0);
    let mut app = App::new();
    app.init_resource::<HeardBy>()
        .insert_resource(ControlledAt(Some(feet)))
        .add_systems(Update, find_ear);
    // A viewer, which has no game.
    app.update();
    let viewer = *app.world().resource::<HeardBy>();
    let mut heard = |listener: Option<u32>, party: bool| {
        let mut snapshot = snapshot.clone();
        if let Some(listener) = listener {
            snapshot.talk.conversations.push(Conversation {
                listener: ObjectId(listener),
                party,
                ..Conversation::default()
            });
        }
        let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
        app.insert_resource(PresentedSnapshot(presented, Vec::new()));
        app.update();
        *app.world().resource::<HeardBy>()
    };
    let ear = HeardBy {
        films: false,
        ear: Some(feet + Vec3::Z * super::walls::EAR_M),
    };
    let camera = HeardBy {
        films: true,
        ear: None,
    };
    let other = body.0.wrapping_add(1);
    let seen = [
        heard(None, false),
        heard(Some(body.0), false),
        heard(Some(other), true),
        heard(Some(other), false),
    ];
    check(
        viewer == HeardBy::default() && seen == [ear, camera, camera, ear],
        format!("in a viewer {viewer:?}, then {seen:?}"),
    )
}
