//! Checks of the sounds of vehicles and ships (`kjk sim probes`, group "ship sounds").

use audio::{Channel, Clip, Emitter, Falloff, HullWay, Listener, Mixer, Output, Passage, Sound};
use bevy::math::Vec3;
use bevy::transform::components::GlobalTransform;
use sim::probe::{Checks, check};

use super::{
    Ear, FAR_IN_SPACE_M, SILENT, SOUND_IN_SPACE_M_S, SpaceSound, THROUGH_THE_HULL,
    THROUGH_THE_SHIP, UNIT, engines, passages, room_of, shift,
};

const RATE: u32 = 44_100;

/// A tone of `hertz` that lasts for a second.
fn tone(hertz: f32) -> Clip {
    let step = std::f32::consts::TAU * hertz / RATE as f32;
    let samples = (0..RATE).map(|nth| (step * nth as f32).sin() * 0.5);
    Clip::from_stereo(RATE, samples.map(|one| [one, one]).collect())
}

/// How loud a mix is.
fn loudness(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    (sum / samples.len().max(1) as f32).sqrt()
}

/// `clip`, which comes `way` and is heard alike everywhere.
fn sound(clip: Clip, way: HullWay) -> Sound {
    Sound {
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
        hull: way,
    }
}

/// How loud `clip` is after it came `way`, of which `passage` is left.
fn heard(clip: Clip, way: HullWay, passage: Passage) -> Result<f32, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    mixer.set_passage(way, passage);
    mixer.play_at(0.0, sound(clip, way));
    mixer.advance(100.0);
    Ok(loudness(&mixer.advance(500.0)))
}

/// The walls of a cabin take more from the high notes than from the low ones, and they do not
/// change the sounds that come directly.
fn through_the_hull() -> Result<String, String> {
    let left = |hertz: f32, way: HullWay| -> Result<f32, String> {
        let [plain, through] = [Passage::OPEN, THROUGH_THE_HULL].map(|passage| {
            let clip = tone(hertz);
            heard(clip, way, passage)
        });
        Ok(through? / plain?)
    };
    let (low, high) = (
        left(150.0, HullWay::Outside)?,
        left(4_000.0, HullWay::Outside)?,
    );
    let direct = left(4_000.0, HullWay::Direct)?;
    check(
        (low - THROUGH_THE_HULL.gain).abs() < 0.08 && high < 0.05 && (direct - 1.0).abs() < 0.01,
        format!(
            "{low:.2} of a tone with 150 Hz, {high:.3} of one with 4,000 Hz and {direct:.2} of a sound that comes directly are left"
        ),
    )
}

/// The most that two mixes differ.
fn difference(one: &[f32], other: &[f32]) -> f32 {
    let steps = one
        .iter()
        .zip(other)
        .map(|(one, other)| (one - other).abs());
    let is_longer = u8::from(one.len() != other.len());
    steps.fold(is_longer.into(), f32::max)
}

/// The room answers what the listener hears of a sound. A sound that the hull keeps out has no
/// echo, and one that comes through it has a softer one than a sound in the room.
fn echoes() -> Result<String, String> {
    const HANGAR: u8 = 10;
    let tail = |way: HullWay, passage: Passage| -> Result<f32, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.set_echo(1.0);
        mixer.set_room(HANGAR);
        mixer.set_passage(way, passage);
        // The room grows to its size.
        mixer.advance(0.0);
        mixer.advance(1_000.0);
        mixer.play_at(1_000.0, sound(tone(440.0), way));
        // The tone lasts for a second.
        mixer.advance(2_050.0);
        Ok(loudness(&mixer.advance(2_600.0)))
    };
    let direct = tail(HullWay::Direct, Passage::OPEN)?;
    let through = tail(HullWay::Outside, THROUGH_THE_HULL)?;
    let kept_out = tail(HullWay::Outside, SILENT)?;
    let rooms = [
        (room_of(true, false), Some(0)),
        (room_of(false, true), Some(audio::room::DRY)),
        (room_of(false, false), None),
    ];
    check(
        direct > 0.001
            && through > 0.0
            && through < direct * 0.6
            && kept_out < 1e-6
            && rooms.iter().all(|(is, wanted)| is == wanted),
        format!(
            "the echo of a tone in a hangar is {direct:.4}, that of one through the hull {through:.4}, and that of one kept out {kept_out:.7}. The rooms: {rooms:?}"
        ),
    )
}

/// A hull that is open changes no sound. While it closes and opens again, nothing clicks.
fn open_hull() -> Result<String, String> {
    let play = |way: HullWay, changes: bool| -> Result<Vec<f32>, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.advance(0.0);
        mixer.play_at(0.0, sound(tone(220.0), way));
        let mut mix = Vec::new();
        for frame in 1..=60 {
            let now = f64::from(frame) * 16.0;
            if changes && frame == 10 {
                mixer.set_passage(way, THROUGH_THE_HULL);
            }
            if changes && frame == 30 {
                mixer.set_passage(way, Passage::OPEN);
            }
            mix.extend(mixer.advance(now));
        }
        Ok(mix)
    };
    let steepest = |mix: &[f32]| {
        let steps = mix.iter().zip(mix.iter().skip(2));
        steps.fold(0.0_f32, |most, (one, next)| most.max((next - one).abs()))
    };
    let direct = play(HullWay::Direct, false)?;
    let (own, outside) = (play(HullWay::Own, false)?, play(HullWay::Outside, false)?);
    let differ = difference(&direct, &own).max(difference(&direct, &outside));
    let changing = play(HullWay::Outside, true)?;
    let (steady, step) = (steepest(&direct), steepest(&changing));
    // The hull has opened again half a second before the end of the tone.
    let end = direct.len() * 9 / 10;
    let back = difference(&direct[end..], &changing[end..]);
    check(
        differ == 0.0 && step < steady * 1.2 && back == 0.0,
        format!(
            "an open hull changes the mix by {differ}. The steepest step is {step:.4} while the hull closes and opens, and {steady:.4} without a hull. After it has opened the mix differs by {back}"
        ),
    )
}

/// Each style lets through what its description says.
fn styles() -> Result<String, String> {
    use SpaceSound::{Cinematic, Cockpit, Vacuum};
    let open = [Passage::OPEN; 2];
    let in_ship = [THROUGH_THE_SHIP, THROUGH_THE_HULL];
    let only_ship = [THROUGH_THE_SHIP, SILENT];
    // The style, whether the ship is in space, whether the camera is inside, and what is left.
    let wanted = [
        (Cinematic, true, false, open),
        (Cinematic, true, true, in_ship),
        (Cockpit, true, false, only_ship),
        (Cockpit, true, true, only_ship),
        (Vacuum, true, false, [SILENT; 2]),
        (Vacuum, true, true, only_ship),
        // There is air on the ground.
        (Cinematic, false, false, open),
        (Cockpit, false, false, open),
        (Vacuum, false, false, open),
        (Vacuum, false, true, in_ship),
    ];
    let wrong: Vec<String> = (wanted.iter())
        .filter(|(style, is_space, in_cabin, left)| passages(*style, *is_space, *in_cabin) != *left)
        .map(|case| format!("{case:?}"))
        .collect();
    let silent = heard(tone(440.0), HullWay::Outside, SILENT)?;
    let names = [
        ("cinematic", Cinematic),
        ("cockpit", Cockpit),
        ("vacuum", Vacuum),
        ("", Cinematic),
    ];
    let is_named = names
        .iter()
        .all(|(name, style)| SpaceSound::named(name) == *style);
    check(
        wrong.is_empty() && silent < 1e-4 && is_named,
        format!(
            "{} cases, wrong ones: {wrong:?}. A silent way leaves {silent:.5}",
            wanted.len()
        ),
    )
}

/// A ship that comes closer sounds higher, one that goes away lower, and one that flies beside the
/// listener as it is. No speed makes a sound more than twice as high.
fn doppler() -> Result<String, String> {
    let at = Vec3::new(500.0, 0.0, 0.0);
    let own = (Vec3::ZERO, Vec3::new(200.0, 0.0, 0.0));
    let heard = |speed: f32| {
        let source = (at, Vec3::new(speed, 0.0, 0.0));
        shift(own, source, SOUND_IN_SPACE_M_S)
    };
    let (closer, beside, away) = (heard(-200.0), heard(200.0), heard(600.0));
    let (fastest, back) = (heard(-90_000.0), heard(90_000.0));
    let across = shift(own, (at, Vec3::new(200.0, 300.0, 0.0)), SOUND_IN_SPACE_M_S);
    check(
        (closer - 1.5).abs() < 0.001
            && beside == 1.0
            && (away - 0.75).abs() < 0.001
            && fastest == 2.0
            && back == 0.5
            && across == 1.0,
        format!(
            "closer {closer:.2}, beside {beside:.2}, away {away:.2}, across {across:.2}, at most {fastest:.1} and at least {back:.1} times as high"
        ),
    )
}

/// In space an engine is heard up to 10 km away, and each kilometre makes it softer. The guess that
/// picks the loudest engines is what the mixer does.
fn far_away() -> Result<String, String> {
    let ear = Ear {
        at: Vec3::ZERO,
        vel: Vec3::ZERO,
        ship: None,
        is_space: true,
        passages: [Passage::OPEN; 2],
    };
    let near_m = 60.0;
    let listener = Listener::default();
    let mut last = f32::INFINITY;
    let mut said = Vec::new();
    for km in [0.05, 0.5, 2.0, 5.0, 9.0, 10.1] {
        let at = Vec3::new(km * 1_000.0, 0.0, 0.0);
        let emitter = Emitter {
            at: at / UNIT,
            entity: None,
            falloff: ear.range(near_m),
        };
        let (left, right) = audio::spatial::gains(&listener, &emitter);
        let guess = ear.loudness(at, near_m, HullWay::Outside);
        if (left.max(right) * 2.0 - guess).abs() > 0.02 || guess > last {
            return Err(format!(
                "at {km} km the mixer has {left:.4} and {right:.4}, and the guess is {guess:.4}"
            ));
        }
        last = guess;
        said.push(format!("{km} km {guess:.4}"));
    }
    check(
        last == 0.0 && FAR_IN_SPACE_M == 10_000.0,
        format!("how loud an engine is: {}", said.join(", ")),
    )
}

/// The clips of the engines are loud enough, have no part that is too loud, and go on at the start
/// as they stop at the end.
fn engines_without_end() -> Result<String, String> {
    let mut said = Vec::new();
    for engine in engines::ALL {
        let samples = engine.samples();
        let steps = samples.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        let steepest = steps.fold(0.0, f32::max);
        let seam = (samples[0] - samples[samples.len() - 1]).abs();
        let peak = samples
            .iter()
            .fold(0.0_f32, |peak, one| peak.max(one.abs()));
        let loud = loudness(&samples);
        if seam > steepest || peak > 0.81 || loud < 0.05 {
            return Err(format!(
                "{}: the step at the seam is {seam:.3} and the steepest one {steepest:.3}. The peak is {peak:.2} and the loudness {loud:.2}",
                engine.name
            ));
        }
        said.push(format!("{} {loud:.2}", engine.name));
    }
    let kinds = ["space", "atmosphere", "hover", "wheeled", "walker", "rail"];
    let named = kinds
        .iter()
        .filter(|kind| engines::named(engines::usual(kind)).is_some());
    check(
        named.count() == kinds.len(),
        format!("the loudness of the engines: {}", said.join(", ")),
    )
}

/// The ear stays at its place in the area when the origin of the pictures moves, so no sound jumps.
fn origin_moves() -> Result<String, String> {
    use crate::scene::{RenderOrigin, to_bevy_world};
    let place = Vec3::new(4_010.0, -350.0, 60.0);
    let engine = place + Vec3::new(30.0, 12.0, 0.0);
    let mut origin = RenderOrigin::default();
    let heard = |origin: &RenderOrigin| {
        let camera = GlobalTransform::from_translation(to_bevy_world(place, Some(origin)));
        let at = crate::scene_camera::eye_of_with_origin(&camera, Some(origin)).eye * UNIT;
        (at, at.distance(engine))
    };
    let (before, far) = heard(&origin);
    let moved = origin.follow_camera(to_bevy_world(place, Some(&origin)));
    let (after, still_far) = heard(&origin);
    check(
        moved.is_some() && before.distance(after) < 0.01 && (far - still_far).abs() < 0.01,
        format!(
            "the origin moves by {:.0} m. The ear moves by {:.4} m, and the engine is {far:.2} m away before and {still_far:.2} m after",
            moved.unwrap_or(Vec3::ZERO).length(),
            before.distance(after)
        ),
    )
}

/// The probe group `ship sounds`.
pub fn probes() -> Checks {
    vec![
        ("sounds through the hull of a ship", through_the_hull()),
        ("a hull and the echo of a room", echoes()),
        ("a hull that is open", open_hull()),
        ("the styles of sound in space", styles()),
        ("ships that come closer sound higher", doppler()),
        ("engines that are far away", far_away()),
        ("engines play without an end", engines_without_end()),
        ("no sound jumps when the origin moves", origin_moves()),
    ]
}
