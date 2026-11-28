//! Sound files decoded a piece at a time, the one way a `Clip` (decoded
//! whole) and a `Stream` (as it plays) are both decoded.

use std::io::Cursor;
use std::sync::Arc;

use fmt_odyssey::wav::{Coding, Ima, Wav};
use kira::Frame;
use symphonia::core::audio::conv::FromSample;
use symphonia::core::audio::{Channels, GenericAudioBufferRef, Position};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoder;
use symphonia::core::formats::{FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;

/// How far into a file a WAV's `RIFF` is looked for.
const JUNK_MOST: usize = 1024;

/// A sound's coded bytes, shared by whatever decodes them.
#[derive(Clone)]
pub(crate) enum Coded {
    /// A file symphonia reads: an MP3, a PCM WAV, a FLAC.
    File(Arc<[u8]>),
    /// IMA ADPCM, which it does not (its blocks are decoded by `Ima`).
    Ima(Arc<[u8]>, Ima),
}

impl Coded {
    /// A WAV, MP3 or FLAC file. Bytes before a WAV's `RIFF` (some of
    /// KOTOR's carry a header of their own there) are passed over, and an
    /// MP3's count of none is not believed (`uncounted`).
    pub(crate) fn file(bytes: &[u8]) -> Coded {
        let at = bytes
            .windows(4)
            .take(JUNK_MOST)
            .position(|w| w == b"RIFF")
            .unwrap_or(0);
        let mut kept: Vec<u8> = bytes[at..].into();
        uncounted(&mut kept);
        Coded::File(kept.into())
    }

    /// A KOTOR WAV: its MP3 taken out of its RIFF, IMA ADPCM by its
    /// blocks, a PCM file as it is.
    pub(crate) fn kotor(bytes: &[u8]) -> Result<Coded, String> {
        let wav = Wav::parse(bytes).map_err(|error| error.to_string())?;
        match wav.coding {
            Coding::Mp3 => Ok(Coded::file(wav.data)),
            Coding::Ima { .. } => wav
                .ima()
                .map(|ima| Coded::Ima(wav.data.into(), ima))
                .ok_or_else(|| "an IMA ADPCM layout that does not read".into()),
            Coding::Pcm { .. } => Ok(Coded::file(wav.riff)),
        }
    }

    /// The bytes kept.
    pub(crate) fn len(&self) -> usize {
        match self {
            Coded::File(bytes) | Coded::Ima(bytes, _) => bytes.len(),
        }
    }
}

/// Where a decoder is in its sound.
enum Source {
    File {
        reader: Box<dyn FormatReader>,
        decoder: Box<dyn AudioDecoder>,
        track: u32,
    },
    Ima {
        data: Arc<[u8]>,
        ima: Ima,
        next: usize,
    },
}

/// A sound decoded from its start, a piece (a packet, a block) at a time,
/// into stereo frames as kira plays them.
pub(crate) struct Decoder {
    rate: u32,
    source: Source,
}

impl Decoder {
    pub(crate) fn open(coded: &Coded) -> Result<Decoder, String> {
        match coded {
            Coded::File(bytes) => {
                let stream = MediaSourceStream::new(
                    Box::new(Cursor::new(bytes.clone())),
                    Default::default(),
                );
                let reader = symphonia::default::get_probe()
                    .probe(
                        &Default::default(),
                        stream,
                        Default::default(),
                        Default::default(),
                    )
                    .map_err(|error| error.to_string())?;
                let track = reader
                    .default_track(TrackType::Audio)
                    .ok_or("no audio track")?;
                let Some(CodecParameters::Audio(params)) = track.codec_params.as_ref() else {
                    return Err("no audio track".into());
                };
                let rate = params.sample_rate.ok_or("no sample rate")?;
                let decoder = symphonia::default::get_codecs()
                    .make_audio_decoder(params, &Default::default())
                    .map_err(|error| error.to_string())?;
                let track = track.id;
                Ok(Decoder {
                    rate,
                    source: Source::File {
                        reader,
                        decoder,
                        track,
                    },
                })
            }
            Coded::Ima(data, ima) => {
                // ponytail: IMA ADPCM of more than two channels is still
                // refused (none of the 55 IMA WAVs K1 ships has more, and
                // TSL and JA ship none); its interleaved samples would go
                // through `downmix` as a symphonia buffer's planes do.
                if !(1..=2).contains(&ima.channels) {
                    return Err(STEREO_MOST.into());
                }
                Ok(Decoder {
                    rate: ima.rate,
                    source: Source::Ima {
                        data: data.clone(),
                        ima: *ima,
                        next: 0,
                    },
                })
            }
        }
    }

    /// Frames a second.
    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// The next frames (never none), `None` at the end.
    pub(crate) fn next(&mut self) -> Result<Option<Vec<Frame>>, String> {
        loop {
            let frames = match &mut self.source {
                Source::File {
                    reader,
                    decoder,
                    track,
                } => {
                    let packet = match reader.next_packet() {
                        Ok(Some(packet)) => packet,
                        Ok(None) => return Ok(None),
                        Err(error) => return Err(error.to_string()),
                    };
                    if packet.track_id != *track {
                        continue;
                    }
                    let buffer = decoder.decode(&packet).map_err(|error| error.to_string())?;
                    frames(&buffer)?
                }
                Source::Ima { data, ima, next } => {
                    let Some(samples) = ima.block(data, *next) else {
                        return Ok(None);
                    };
                    *next += 1;
                    let sample = |s: &i16| f32::from_sample(*s);
                    match ima.channels {
                        1 => samples
                            .iter()
                            .map(|s| Frame::from_mono(sample(s)))
                            .collect(),
                        _ => samples
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|[left, right]| Frame::new(sample(left), sample(right)))
                            .collect(),
                    }
                }
            };
            if !frames.is_empty() {
                return Ok(Some(frames));
            }
        }
    }
}

const STEREO_MOST: &str = "more than two channels";

/// How far into an MP3's first frame its `Xing` or `Info` tag is looked
/// for (after the frame's header and side information).
const TAG_MOST: usize = 64;

/// An MP3 whose first frame's `Xing` (or `Info`) tag counts no frames
/// (many of JA's footsteps: rug, wood, snow, water, gravel) plays as JA
/// plays it, every frame after it: the tag is blanked, and its frame
/// decodes as the silent frame it is. Symphonia believes the count and
/// would decode nothing.
fn uncounted(bytes: &mut [u8]) {
    if !bytes.starts_with(&[0xff]) || bytes.get(1).is_none_or(|b| b & 0xe0 != 0xe0) {
        return;
    }
    let Some(at) = bytes
        .windows(4)
        .take(TAG_MOST)
        .position(|w| w == b"Xing" || w == b"Info")
    else {
        return;
    };
    let word = |from: usize| {
        bytes
            .get(from..from + 4)
            .map(|b| u32::from_be_bytes(b.try_into().expect("4 bytes")))
    };
    let counts_frames = word(at + 4).is_some_and(|flags| flags & 1 != 0);
    if counts_frames && word(at + 8) == Some(0) {
        bytes[at..at + 4].fill(0);
    }
}

/// A decoded packet's frames: mono heard in both ears, more than two
/// channels mixed down to two (`downmix`).
fn frames(buffer: &GenericAudioBufferRef) -> Result<Vec<Frame>, String> {
    let mut planes: Vec<Vec<f32>> = Vec::new();
    buffer.copy_to_vecs_planar(&mut planes);
    match planes.as_slice() {
        [mono] => Ok(mono.iter().map(|&s| Frame::from_mono(s)).collect()),
        [left, right] => Ok(left
            .iter()
            .zip(right)
            .map(|(&left, &right)| Frame::new(left, right))
            .collect()),
        _ => {
            // Ambisonics and unnamed channels have no sides to mix to.
            //
            // ponytail: a plain (tag 1) WAV has no channel mask, so symphonia
            // names its N channels by the first N bits of the WAVE mask (FL
            // FR FC LFE RL RR FLC FRC). A quad (FL FR RL RR) then hears its
            // rear left as a centre, in both sides at 0.7071, and loses its
            // rear right as the LFE. A 5.0 (FL FR C SL SR) loses its side
            // left as the LFE and hears its side right as a rear left, on
            // the LEFT. A 6.1 is mis-mixed as well. A 7.1 happens to mix
            // right (its sides read as FLC and FRC, which go to the same
            // sides at the same gain). An extensible WAV's mask is read as
            // it is. Upgrade: give a plain WAV of 4, 5 or 7 channels its
            // usual layout (quad, 5.0, 6.1) here if a mod ships one.
            let Channels::Positioned(positions) = buffer.spec().channels() else {
                return Err("more than two channels, not placed as speakers".into());
            };
            let gains = downmix(*positions);
            let length = planes.first().map_or(0, Vec::len);
            Ok((0..length)
                .map(|at| {
                    (planes.iter().zip(&gains))
                        .map(|(plane, &[left, right])| {
                            Frame::new(plane[at] * left, plane[at] * right)
                        })
                        .fold(Frame::ZERO, |sum, part| sum + part)
                })
                .collect())
        }
    }
}

/// Each channel's gains into the left and the right side, in a buffer's
/// order (its positions' bits, lowest first), as ITU-R BS.775 mixes 5.1
/// down to stereo (Recommendation BS.775-3, table 2: left = L + 0.7071 C +
/// 0.7071 Ls, right = R + 0.7071 C + 0.7071 Rs, the LFE left out): the
/// front pair as it is, a centre (front, rear, top, bottom) in both sides
/// at 0.7071 (−3 dB), any other channel on its own side at 0.7071, an LFE
/// in neither. ponytail: no overload guard, as BS.775 has none: channels
/// loud at once can sum past full scale (2.41 times it at most for 5.1);
/// scale each side by its gains' sum if a sound is heard clipping.
fn downmix(positions: Position) -> Vec<[f32; 2]> {
    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let left = Position::REAR_LEFT
        | Position::FRONT_LEFT_CENTER
        | Position::SIDE_LEFT
        | Position::TOP_FRONT_LEFT
        | Position::TOP_REAR_LEFT
        | Position::TOP_SIDE_LEFT
        | Position::BOTTOM_FRONT_LEFT
        | Position::FRONT_LEFT_WIDE;
    let right = Position::REAR_RIGHT
        | Position::FRONT_RIGHT_CENTER
        | Position::SIDE_RIGHT
        | Position::TOP_FRONT_RIGHT
        | Position::TOP_REAR_RIGHT
        | Position::TOP_SIDE_RIGHT
        | Position::BOTTOM_FRONT_RIGHT
        | Position::FRONT_RIGHT_WIDE;
    (0..u64::BITS)
        .map(|bit| Position::from_bits_retain(1 << bit))
        .filter(|one| positions.contains(*one))
        .map(|one| {
            if one == Position::FRONT_LEFT {
                [1.0, 0.0]
            } else if one == Position::FRONT_RIGHT {
                [0.0, 1.0]
            } else if (Position::LFE1 | Position::LFE2).contains(one) {
                [0.0, 0.0]
            } else if left.contains(one) {
                [H, 0.0]
            } else if right.contains(one) {
                [0.0, H]
            } else {
                [H, H]
            }
        })
        .collect()
}
