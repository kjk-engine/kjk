//! The sound device the mix plays on, and the stream it opens there.
//!
//! On macOS the system's default device is used with its own default
//! stream, in 32-bit floats. A stream on the default device follows the
//! system's default device by itself.
//!
//! On Windows the default device is used at its own rate and channel
//! count, and Windows converts kjk's samples to the device's format. A
//! device with one or two channels is written in 32-bit floats. A device
//! with more than two channels is written in 32-bit integers
//! (`windows_format`). Razer's 7.1 device, which THX Spatial Audio
//! presents, garbles a float stream with more than two channels and plays an
//! integer one cleanly (kjk issue 402). Windows Sonic, Dolby Atmos for
//! Headphones, DTS Headphone:X and real 5.1 and 7.1 sound cards present
//! 6 or 8 channels too, and play the integer stream as well.
//! The stream is written `WINDOWS_AHEAD_MS` ahead (`ahead`). The stream
//! Windows opens by default is written only one device period ahead,
//! usually 10 ms. A game that keeps every core busy then makes the device
//! run dry many times a second, and the player hears a constant crackle
//! over a faint mix. A device that refuses a stream written that far ahead
//! is written with its own buffer instead, in the same sample type.
//! For a few seconds after the default device changes, Windows can refuse
//! to read its default device ("Cannot change thread mode after it is
//! set"), while the same endpoint, found by its id in the list of devices,
//! still opens. The choices then name that endpoint (`windows_choices`).
//!
//! Linux sound goes through ALSA, and
//! ALSA's defaults go wrong in a few ways there, so the stream is chosen
//! here instead (`linux`):
//!
//! - A device whose preferred format is 16- or 32-bit integers cannot open
//!   a float stream with the settings it reports as its default, so a float
//!   configuration the device supports is looked for, and another device
//!   (`pipewire`, `pulse`, `default`) when this one has none.
//! - Each period is asked to be `LINUX_PERIOD` frames, within what the
//!   device allows. Very short periods on PipeWire's and PulseAudio's ALSA
//!   plugins run dry under a game's load and crackle.
//!
//! Each choice is tried in turn (`choices`), down to the default device's
//! own stream in 32-bit floats, so a device that refuses one still plays.
//! The choices are made again each time the stream opens again
//! (`openings`), so a new default device gets a stream of its own rate,
//! channel count and sample type.

use kira::backend::cpal::cpal::traits::{DeviceTrait, HostTrait};
use kira::backend::cpal::cpal::{
    self, BufferSize, Device, SampleFormat, StreamConfig, SupportedBufferSize,
    SupportedStreamConfig, SupportedStreamConfigRange,
};

use crate::output::Opening;

/// The frames in each period of a Linux stream: about 21 ms at 48 kHz.
pub const LINUX_PERIOD: u32 = 1024;

/// How far ahead of the device a Windows stream is written, in ms.
pub const WINDOWS_AHEAD_MS: u32 = 40;

/// The ALSA devices tried when the default one has no float stream, best
/// first. PipeWire's and PulseAudio's plugins and ALSA's own default all
/// convert samples to what the hardware takes.
const ALSA_FALLBACKS: [&str; 3] = ["pipewire", "pulse", "default"];

/// One way to open the sound device: the device (the system's default when
/// `None`), the stream's settings (the device's own when `None`), and the
/// type of the samples kjk writes to it.
#[derive(Clone)]
pub struct Choice {
    pub device: Option<Device>,
    pub config: Option<StreamConfig>,
    pub format: SampleFormat,
}

impl Choice {
    /// A stream on `device` with `config`, written in 32-bit floats.
    fn float(device: Option<Device>, config: Option<StreamConfig>) -> Choice {
        Choice {
            device,
            config,
            format: SampleFormat::F32,
        }
    }
}

/// The ways to open the sound device, best first, as the devices are now.
/// The last one is always the default device's own stream in 32-bit floats.
pub fn choices() -> Vec<Choice> {
    let mut choices = if cfg!(target_os = "linux") {
        linux()
    } else if cfg!(target_os = "windows") {
        windows_choices()
    } else {
        Vec::new()
    };
    choices.push(Choice::float(None, None));
    choices
}

/// The Windows choices on the default device. When Windows cannot read the
/// default device, they name the same endpoint, found by its id, and end
/// with that endpoint's own stream in 32-bit floats.
fn windows_choices() -> Vec<Choice> {
    let host = cpal::default_host();
    let Some(default) = host.default_output_device() else {
        return Vec::new();
    };
    if let Ok(config) = default.default_output_config() {
        return windows(&config);
    }
    let Some(endpoint) = endpoint(&host, &default) else {
        return Vec::new();
    };
    let Ok(config) = endpoint.default_output_config() else {
        return Vec::new();
    };
    let mut choices: Vec<Choice> = windows(&config)
        .into_iter()
        .map(|choice| Choice {
            device: Some(endpoint.clone()),
            ..choice
        })
        .collect();
    choices.push(Choice::float(Some(endpoint), None));
    choices
}

/// The device in `host`'s list of devices with `default`'s id.
fn endpoint(host: &cpal::Host, default: &Device) -> Option<Device> {
    let id = default.id().ok()?;
    host.output_devices()
        .ok()?
        .find(|device| device.id().ok().as_ref() == Some(&id))
}

/// The Windows choices for a default device whose own stream is `default`:
/// that stream written `WINDOWS_AHEAD_MS` ahead, in `windows_format`, then
/// the same with the device's own buffer. No device is named, so each
/// stream opens on the device that is the default when it opens.
pub fn windows(default: &SupportedStreamConfig) -> Vec<Choice> {
    let format = windows_format(default.channels());
    let ahead = ahead(default);
    let own_buffer = StreamConfig {
        buffer_size: BufferSize::Default,
        ..ahead
    };
    [ahead, own_buffer]
        .into_iter()
        .map(|config| Choice {
            device: None,
            config: Some(config),
            format,
        })
        .collect()
}

/// The streams to try for `choices()`, best first, each described for the
/// log, and why the choices left out cannot open. Two choices that come to
/// the same stream are tried once.
pub(crate) fn openings() -> (Vec<Opening>, Vec<String>) {
    let mut openings: Vec<Opening> = Vec::new();
    let mut refusals = Vec::new();
    for choice in choices() {
        match resolve(&choice) {
            Ok(opening) => {
                let tried = openings.iter().any(|other| {
                    other.config == opening.config
                        && other.format == opening.format
                        && other.described == opening.described
                });
                if !tried {
                    openings.push(opening);
                }
            }
            Err(refusal) => refusals.push(refusal),
        }
    }
    (openings, refusals)
}

/// The stream `choice` opens as the devices are now: the device's own
/// stream where `choice` leaves it to the device, described for the log.
fn resolve(choice: &Choice) -> Result<Opening, String> {
    let device = match &choice.device {
        Some(device) => device.clone(),
        None => cpal::default_host()
            .default_output_device()
            .ok_or("no default sound device")?,
    };
    let own = device.default_output_config();
    let config = match (choice.config, &own) {
        (Some(config), _) => config,
        (None, Ok(own)) => own.config(),
        (None, Err(error)) => return Err(error.to_string()),
    };
    // Windows and macOS move a stream on the default device to a new
    // default device. On Linux, kjk opens a new stream instead.
    let follows = choice.device.is_none() && !cfg!(target_os = "linux");
    let mut described = describe(&device, own.ok().as_ref(), &config, choice.format);
    // On Windows, only `windows_choices`' fallback names a device.
    if !follows && cfg!(target_os = "windows") {
        described.push_str(", found by its id because Windows cannot read its default device");
    }
    Ok(Opening {
        device: choice.device.clone(),
        config,
        format: choice.format,
        headphones: worn(&device) && config.channels <= 2,
        described,
        follows,
    })
}

/// Whether `device` says that it is worn on the ears. Windows and PipeWire
/// say so for a USB or Bluetooth headset. Headphones in the socket of a sound
/// card count as speakers there. A device with more than two channels makes
/// the two for the ears itself (`resolve`).
fn worn(device: &Device) -> bool {
    use kira::backend::cpal::cpal::DeviceType;
    (device.description()).is_ok_and(|device| {
        matches!(
            device.device_type(),
            DeviceType::Headphones | DeviceType::Headset | DeviceType::Earpiece
        )
    })
}

/// The type of the samples kjk writes to a Windows device with `channels`
/// channels: 32-bit floats for one or two, 32-bit integers for more.
pub fn windows_format(channels: u16) -> SampleFormat {
    if channels > 2 {
        SampleFormat::I32
    } else {
        SampleFormat::F32
    }
}

/// The device's own rate and channel count (`default`), written
/// `WINDOWS_AHEAD_MS` ahead.
fn ahead(default: &SupportedStreamConfig) -> StreamConfig {
    let frames = u64::from(default.sample_rate()) * u64::from(WINDOWS_AHEAD_MS) / 1000;
    StreamConfig {
        buffer_size: BufferSize::Fixed(u32::try_from(frames).unwrap_or(u32::MAX)),
        ..default.config()
    }
}

/// The device a stream plays on, for the log: its name, the format it
/// mixes in (`own`), and the stream kjk writes to it.
fn describe(
    device: &Device,
    own: Option<&SupportedStreamConfig>,
    stream: &StreamConfig,
    format: SampleFormat,
) -> String {
    let name = device
        .description()
        .map(|description| description.name().to_string())
        .unwrap_or_else(|error| format!("(no name: {error})"));
    let own = own.map_or_else(
        || "unknown".to_string(),
        |own| {
            format!(
                "{} {} Hz, {} channels",
                own.sample_format(),
                own.sample_rate(),
                own.channels()
            )
        },
    );
    let buffer = match stream.buffer_size {
        BufferSize::Fixed(frames) => format!("{frames} frames"),
        BufferSize::Default => "the device's own size".to_string(),
    };
    format!(
        "device \"{name}\" mixes in {own}; kjk writes {format} {} Hz, {} channels, buffer {buffer}",
        stream.sample_rate, stream.channels
    )
}

/// The Linux choices: a float stream with `LINUX_PERIOD`-frame periods on
/// the default device (or a fallback device), then the same stream with the
/// device's own period.
fn linux() -> Vec<Choice> {
    let host = cpal::default_host();
    let default = host.default_output_device();
    let others = host
        .output_devices()
        .map(|devices| devices.collect::<Vec<_>>())
        .unwrap_or_else(|_| Vec::new());
    let mut fallbacks: Vec<Device> = others
        .into_iter()
        .filter_map(|device| {
            let rank = ALSA_FALLBACKS
                .iter()
                .position(|name| *name == pcm_name(&device))?;
            Some((rank, device))
        })
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_values()
        .collect();
    if let Some(default) = &default {
        fallbacks.retain(|device| device.id().ok() != default.id().ok());
    }
    let Some((device, config)) = default
        .into_iter()
        .chain(fallbacks)
        .find_map(|device| float_config(&device).map(|config| (device, config)))
    else {
        return Vec::new();
    };
    let own_period = StreamConfig {
        buffer_size: BufferSize::Default,
        ..config
    };
    let mut choices = vec![Choice::float(Some(device.clone()), Some(config))];
    if own_period != config {
        choices.push(Choice::float(Some(device), Some(own_period)));
    }
    choices
}

/// The PCM name of an ALSA device (`default`, `pipewire`, `hw:0,0`).
fn pcm_name(device: &Device) -> String {
    device
        .id()
        .map(|id| id.id().to_string())
        .unwrap_or_else(|_| String::new())
}

/// A float stream `device` can open (`pick`), or `None`.
fn float_config(device: &Device) -> Option<StreamConfig> {
    let ranges: Vec<_> = device.supported_output_configs().ok()?.collect();
    pick(device.default_output_config().ok().as_ref(), &ranges)
}

/// The stream to open, from the device's default and the ranges it
/// supports: the default when it is float, else the best float range
/// (`cmp_default_heuristics`: stereo, then 48 kHz or 44.1 kHz), at the
/// default's rate when that range has it. Its periods are `LINUX_PERIOD`
/// frames, within the range's limits, when the range has limits.
/// `None` when no range is float.
pub fn pick(
    default: Option<&SupportedStreamConfig>,
    ranges: &[SupportedStreamConfigRange],
) -> Option<StreamConfig> {
    let chosen = match default {
        Some(default) if default.sample_format() == SampleFormat::F32 => *default,
        _ => {
            let best = ranges
                .iter()
                .filter(|range| range.sample_format() == SampleFormat::F32)
                .max_by(|a, b| a.cmp_default_heuristics(b))
                .copied()?;
            match default {
                Some(default) if best.contains_rate(default.sample_rate()) => {
                    best.with_sample_rate(default.sample_rate())
                }
                _ => best
                    .try_with_standard_sample_rate()
                    .unwrap_or_else(|| best.with_max_sample_rate()),
            }
        }
    };
    let buffer_size = match chosen.buffer_size() {
        SupportedBufferSize::Range { min, max } => {
            BufferSize::Fixed(LINUX_PERIOD.clamp(*min, (*max).max(*min)))
        }
        SupportedBufferSize::Unknown => BufferSize::Default,
    };
    Some(StreamConfig {
        buffer_size,
        ..chosen.config()
    })
}
