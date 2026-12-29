//! The probes of `sound` (`kjk sim probes`, group "sound pause").

use audio::{Channel, Clip, Emitter, Falloff, HullWay, Mixer, Output, Sound, Stream, Way};
use bevy::math::Vec3;
use sim::probe::{Checks, check};

/// A pause (a menu that pauses the world, a break) stops the world's sounds
/// but lets the interface's play on (issue 389). The menu's own pause can
/// end for a frame while an action made on it takes effect, and that
/// must not stop the interface's sounds either.
pub fn pause_probes() -> Checks {
    let heard = |interface: bool, flicker: bool| -> Result<bool, String> {
        let mut mixer = Mixer::new(Output::Capture)?;
        mixer.advance(0.0);
        let sound = tone()?;
        if interface {
            mixer.play_now(sound);
        } else {
            mixer.play_at(0.0, sound);
            mixer.advance(10.0);
        }
        mixer.hush(true);
        if flicker {
            mixer.advance(20.0);
            mixer.hush(false);
            mixer.advance(40.0);
            mixer.hush(true);
        }
        mixer.advance(100.0);
        // The pause fades what it stops; well after the fade, a stopped
        // sound is silent.
        let later = mixer.advance(300.0);
        Ok(later.iter().any(|sample| sample.abs() > 0.01))
    };
    let both = |flicker: bool| -> Result<String, String> {
        let (interface, world) = (heard(true, flicker)?, heard(false, flicker)?);
        check(
            interface && !world,
            format!("interface sound heard {interface}, world sound heard {world}"),
        )
    };
    vec![
        ("interface sounds play over a pause", both(false)),
        (
            "interface sounds play over a pause that ends for a frame",
            both(true),
        ),
        (
            "non_positional_sound_object_everywhere",
            crate::ambience::non_positional_everywhere_probe(),
        ),
        (
            "occlusion_walls_doors_and_ramp",
            super::wall_probes::walls_and_doors(),
        ),
        (
            "menu_keeps_world_sounds_paused_after_its_opening",
            crate::sim_host::MenuHush::probe(),
        ),
        (
            "foot_tracker_hysteresis_and_cooldown",
            crate::ambience::foot_tracker_probe(),
        ),
        (
            "death_pose_overrides_horrified_hold",
            crate::cast::death_pose_overrides_horrified_hold_probe(),
        ),
        (
            "empty_pcm_wav_decodes_as_silent_clip_and_stream",
            empty_pcm_wav_probe(),
        ),
        (
            "one_shot_global_slot_and_same_name_drop",
            one_shot_slot_probe(),
        ),
        ("bark_voices_share_one_slot", bark_slot_probe()),
    ]
}

/// Empty-data PCM WAVs (common in "mute" sound-replacer mods) decode cleanly as
/// silence for both `Clip::kotor` and `Stream::kotor`, while BioWare's
/// empty-data-chunk MP3 voice files still parse as `Coding::Mp3`.
fn empty_pcm_wav_probe() -> Result<String, String> {
    const RATE: u32 = 22_050;
    let empty_pcm = [
        b"RIFF".as_slice(),
        &36u32.to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &1u16.to_le_bytes(),
        &RATE.to_le_bytes(),
        &(RATE * 2).to_le_bytes(),
        &2u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &0u32.to_le_bytes(),
    ]
    .concat();
    let parsed_pcm = fmt_odyssey::wav::Wav::parse(&empty_pcm).map_err(|e| e.to_string())?;
    let is_pcm = matches!(parsed_pcm.coding, fmt_odyssey::wav::Coding::Pcm { .. })
        && parsed_pcm.data.is_empty();
    let clip = Clip::kotor(&empty_pcm)?;
    let _stream = Stream::kotor(&empty_pcm)?;
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    mixer.play_at(
        0.0,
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
            hull: HullWay::Direct,
        },
    );
    let rendered = mixer.advance(100.0);
    let silent = rendered.iter().all(|s| s.abs() < 1e-6);

    // BioWare fake-WAV voice format: empty `data` chunk followed by an MPEG1 Layer III frame.
    let mut fake_mp3_wav = empty_pcm.clone();
    // Valid 128 kbps 44100 Hz MPEG1 Layer III header (417-byte frame) after a 4-byte pad.
    fake_mp3_wav.extend_from_slice(&[0, 0, 0, 0, 0xff, 0xfb, 0x90, 0x00]);
    fake_mp3_wav.extend(std::iter::repeat_n(0u8, 413));
    let parsed_mp3 = fmt_odyssey::wav::Wav::parse(&fake_mp3_wav).map_err(|e| e.to_string())?;
    let is_mp3 = matches!(parsed_mp3.coding, fmt_odyssey::wav::Coding::Mp3);

    check(
        is_pcm && silent && is_mp3,
        format!("is_pcm={is_pcm}, silent={silent}, is_mp3={is_mp3}"),
    )
}

/// `Channel::OneShot` shares a single global slot across entities (matching
/// K1/TSL's `m_pOneShotStream`), inaudible cues do not cut off playing ones,
/// and `OneShotSlot` drops same-name repeats while allowing different sounds
/// to replace the active one.
fn one_shot_slot_probe() -> Result<String, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    let mut first = tone()?;
    first.channel = Channel::OneShot;
    first.emitter = Emitter {
        at: Vec3::new(1.0, 0.0, 0.0),
        entity: Some(1),
        falloff: Falloff::Range {
            near: 10.0,
            far: 80.0,
            placed: true,
        },
    };
    let mut second = first.clone();
    second.emitter.entity = Some(2);
    let mut far = first.clone();
    far.emitter.entity = Some(3);
    far.emitter.at = Vec3::new(120.0, 0.0, 0.0);

    mixer.play_at(0.0, first);
    mixer.play_at(10.0, second);
    mixer.play_at(20.0, far);
    mixer.advance(30.0);
    let (active_voices, _) = mixer.voices();
    let (started, unheard) = mixer.counts();
    let single_voice = active_voices == 1 && started == 2;
    let far_unheard = unheard == 1;

    let mut slot = super::OneShotSlot::default();
    let a0 = slot.allow("k1/c_tach_bat1", 1000.0, 2000.0);
    let a_dup = !slot.allow("k1/c_tach_bat1", 1500.0, 2000.0);
    let b_cut = slot.allow("k1/n_wook_bat1", 1600.0, 1000.0);
    let a_after_cut = slot.allow("k1/c_tach_bat1", 1700.0, 2000.0);
    let a_after_end = slot.allow("k1/c_tach_bat1", 3700.0, 2000.0);
    slot.forget("k1/c_tach_bat1");
    let a_after_forget = slot.allow("k1/c_tach_bat1", 3800.0, 2000.0);

    let prefixes = crate::ambience::is_one_shot_stream("c_tach_bat1")
        && crate::ambience::is_one_shot_stream("P_Carth_Bat1")
        && crate::ambience::is_one_shot_stream("n_rodian_dead")
        && !crate::ambience::is_one_shot_stream("as_el_alert")
        && !crate::ambience::is_one_shot_stream("pl_door_open")
        && !crate::ambience::is_one_shot_stream("c");

    check(
        single_voice
            && far_unheard
            && a0
            && a_dup
            && b_cut
            && a_after_cut
            && a_after_end
            && a_after_forget
            && prefixes,
        format!(
            "voices={active_voices}, counts=({started},{unheard}), slot=({a0},{a_dup},{b_cut},{a_after_cut},{a_after_end},{a_after_forget}), prefixes={prefixes}",
        ),
    )
}

/// A second of a loud square wave, heard alike everywhere.
/// Barks' voices share one slot (`Channel::Bark`), whoever says them: a
/// second bark, said by another character, cuts off the first. Stopping
/// the slot (`Mixer::stop_channel`, a conversation's line beginning) stops
/// the bark playing and a bark waiting to start, and leaves a
/// conversation's voice (`Channel::Voice`) playing.
fn bark_slot_probe() -> Result<String, String> {
    let mut mixer = Mixer::new(Output::Capture)?;
    mixer.advance(0.0);
    let said_by = |entity: u32, channel: Channel| -> Result<Sound, String> {
        let mut sound = tone()?;
        sound.channel = channel;
        sound.emitter = Emitter {
            at: Vec3::new(1.0, 0.0, 0.0),
            entity: Some(entity),
            falloff: Falloff::Everywhere,
        };
        Ok(sound)
    };
    mixer.play_at(0.0, said_by(1, Channel::Bark)?);
    mixer.advance(10.0);
    let first = mixer.voices().0;
    mixer.play_at(20.0, said_by(2, Channel::Bark)?);
    mixer.advance(30.0);
    let after_second = mixer.voices().0;
    let started = mixer.counts().0;
    // A conversation's voice, a bark waiting to start, then the slot
    // stopped.
    mixer.play_at(40.0, said_by(3, Channel::Voice)?);
    mixer.play_at(500.0, said_by(4, Channel::Bark)?);
    mixer.advance(50.0);
    let before_stop = mixer.voices().0;
    mixer.stop_channel(Channel::Bark);
    mixer.advance(600.0);
    let after_stop = mixer.voices().0;
    let started_after = mixer.counts().0;
    check(
        first == 1
            && after_second == 1
            && started == 2
            && before_stop == 2
            && after_stop == 1
            && started_after == 3,
        format!(
            "voices after the first bark {first}, after the second {after_second} \
             ({started} started); a line's voice and a bark {before_stop}; after the \
             slot stopped {after_stop} ({started_after} started)"
        ),
    )
}

fn tone() -> Result<Sound, String> {
    const RATE: u32 = 22_050;
    let samples: Vec<u8> = (0..RATE)
        .flat_map(|at| {
            let level: i16 = if (at / 50) % 2 == 0 { 20_000 } else { -20_000 };
            level.to_le_bytes()
        })
        .collect();
    let size = u32::try_from(samples.len()).map_err(|error| error.to_string())?;
    // A PCM WAV: 16-bit, one channel.
    let wav = [
        b"RIFF".as_slice(),
        &(36 + size).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &1u16.to_le_bytes(),
        &RATE.to_le_bytes(),
        &(RATE * 2).to_le_bytes(),
        &2u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
        &size.to_le_bytes(),
        &samples,
    ]
    .concat();
    Ok(Sound {
        clip: Clip::decode(&wav)?,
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
