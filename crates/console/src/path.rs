//! Camera paths that scripts play on the film clock
//! (`Timeline`), so a film made twice moves the same way frame for frame.

use crate::script::CameraPose;

/// A camera's place, look and field of view at a moment of the film clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathKey {
    /// Seconds on the film clock.
    pub at: f32,
    pub position: [f32; 3],
    /// Degrees about Z from +X, and up from level.
    pub yaw: f32,
    pub pitch: f32,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// The camera jumps to this key at its time, as a film cuts to a new
    /// shot. Until then it holds the key before.
    pub cut: bool,
}

/// Keys in time order. Between two keys the camera moves on a cubic curve
/// whose speed at each key is the Catmull-Rom one: the way from the key
/// before to the key after, over the time between them. The camera starts
/// and ends at rest, and it also comes to rest at a key that the key before
/// or after repeats, so two equal keys hold a shot. A key that cuts
/// (`PathKey::cut`) starts a new shot: no curve crosses it.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraPath {
    keys: Vec<PathKey>,
}

/// The numbers a key moves: x, y, z, yaw, pitch and fov.
const CHANNELS: usize = 6;

impl CameraPath {
    /// A path through `keys`, which must be in strictly rising time. Each
    /// yaw is turned by whole turns to lie within half a turn of the one
    /// before, so the camera always turns the short way.
    pub fn new(mut keys: Vec<PathKey>) -> Result<CameraPath, String> {
        if keys.is_empty() {
            return Err("a path needs at least one key".into());
        }
        if keys.windows(2).any(|pair| pair[1].at <= pair[0].at) {
            return Err("a path's keys must be in rising time".into());
        }
        // Each yaw turns the short way from the one before. It moves by
        // whole turns only, so two equal yaws stay exactly equal, and a
        // held shot (`slope`) holds still.
        for index in 1..keys.len() {
            let before = keys[index - 1].yaw;
            let turns = ((keys[index].yaw - before) / 360.0).round();
            keys[index].yaw -= turns * 360.0;
        }
        Ok(CameraPath { keys })
    }

    /// Reads a path file: one key a line, `SECONDS X Y Z YAW PITCH FOV`,
    /// then `cut` for a key the camera jumps to, with `#` starting a
    /// comment.
    pub fn parse(text: &str) -> Result<CameraPath, String> {
        let mut keys = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut words: Vec<&str> = line.split_whitespace().collect();
            let cut = words.last() == Some(&"cut");
            if cut {
                words.pop();
            }
            let numbers: Vec<f32> = words
                .iter()
                .map(|word| word.parse::<f32>().ok().filter(|n| n.is_finite()))
                .collect::<Option<_>>()
                .ok_or_else(|| format!("line {}: not a number", number + 1))?;
            let &[at, x, y, z, yaw, pitch, fov] = numbers.as_slice() else {
                return Err(format!(
                    "line {}: a key is seconds x y z yaw pitch fov",
                    number + 1
                ));
            };
            if !(1.0..=170.0).contains(&fov) {
                return Err(format!(
                    "line {}: fov is degrees between 1 and 170",
                    number + 1
                ));
            }
            keys.push(PathKey {
                at,
                position: [x, y, z],
                yaw,
                pitch,
                fov,
                cut,
            });
        }
        CameraPath::new(keys)
    }

    pub fn keys(&self) -> &[PathKey] {
        &self.keys
    }

    /// The last key's time.
    pub fn length(&self) -> f32 {
        self.keys.last().map_or(0.0, |key| key.at)
    }

    /// The camera at `seconds` on the film clock: the first key before the
    /// path starts, and the last one after it ends.
    pub fn at(&self, seconds: f32) -> CameraPose {
        let keys = &self.keys;
        let index = keys.partition_point(|key| key.at <= seconds);
        let values = if index == 0 {
            channels(&keys[0])
        } else if index == keys.len() {
            channels(&keys[keys.len() - 1])
        } else if keys[index].cut {
            channels(&keys[index - 1])
        } else {
            let (a, b) = (index - 1, index);
            let span = keys[b].at - keys[a].at;
            let s = (seconds - keys[a].at) / span;
            let (pa, pb) = (channels(&keys[a]), channels(&keys[b]));
            let (ma, mb) = (self.slope(a), self.slope(b));
            let (s2, s3) = (s * s, s * s * s);
            let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
            let h10 = s3 - 2.0 * s2 + s;
            let h01 = -2.0 * s3 + 3.0 * s2;
            let h11 = s3 - s2;
            std::array::from_fn(|c| {
                h00 * pa[c] + h10 * span * ma[c] + h01 * pb[c] + h11 * span * mb[c]
            })
        };
        CameraPose {
            position: [values[0], values[1], values[2]],
            yaw: values[3],
            pitch: values[4],
            fov: Some(values[5].clamp(1.0, 170.0)),
        }
    }

    /// How fast each channel changes at key `index` (a second).
    fn slope(&self, index: usize) -> [f32; CHANNELS] {
        let keys = &self.keys;
        if index == 0 || index + 1 == keys.len() {
            return [0.0; CHANNELS];
        }
        // At a cut the shot's own side alone gives the speed.
        let first = if keys[index].cut { index } else { index - 1 };
        let last = if keys[index + 1].cut {
            index
        } else {
            index + 1
        };
        if first == last {
            return [0.0; CHANNELS];
        }
        let (before, here, after) = (
            channels(&keys[first]),
            channels(&keys[index]),
            channels(&keys[last]),
        );
        if (first < index && before == here) || (last > index && here == after) {
            return [0.0; CHANNELS];
        }
        let span = keys[last].at - keys[first].at;
        std::array::from_fn(|c| (after[c] - before[c]) / span)
    }
}

fn channels(key: &PathKey) -> [f32; CHANNELS] {
    let [x, y, z] = key.position;
    [x, y, z, key.yaw, key.pitch, key.fov]
}

/// The rain's intensity going from `from` to `to` over `seconds`, starting
/// `start` seconds into the film clock. It eases in and out (smoothstep),
/// and holds `from` before and `to` after.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainRamp {
    pub from: f32,
    pub to: f32,
    pub seconds: f32,
    pub start: f32,
}

impl RainRamp {
    /// The intensity at `clock` seconds of the film clock.
    pub fn at(&self, clock: f32) -> f32 {
        let s = if self.seconds > 0.0 {
            ((clock - self.start) / self.seconds).clamp(0.0, 1.0)
        } else if clock >= self.start {
            1.0
        } else {
            0.0
        };
        let eased = s * s * (3.0 - 2.0 * s);
        self.from + (self.to - self.from) * eased
    }
}
