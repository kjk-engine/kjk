//! A performance of a face: how strong each control is, how the head is held
//! and where the eyes point, moment by moment. Speech with acting is played
//! as one, and so is the movement of a filmed actor (docs/FACE.md).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}

/// The movement of a face, `rate` values a second.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub rate: f32,
    /// The strength of each control that moves, by its name. A name without
    /// its side stands for the left and the right one.
    pub controls: BTreeMap<String, Vec<f32>>,
    /// How far the lips are held shut for a B, M or P, from 0 to 1. The face
    /// that plays the take closes its own lips by this much.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seal: Vec<f32>,
    /// How far the lower lip is held against the upper teeth for an F or V.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tuck: Vec<f32>,
    /// How far blinks close the eyes, from 0 to 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lids: Vec<f32>,
    /// How long (seconds) before the sound the take begins.
    #[serde(default)]
    pub lead: f32,
    /// How far (degrees) the head is turned to the character's left, raised,
    /// and tilted to the left ear.
    #[serde(default)]
    pub head: Vec<[f32; 3]>,
    /// The same for the trunk of someone who laughs, and how far (metres) the
    /// left and the right shoulder go up. Empty in a line without a laugh.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trunk: Vec<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shoulders: Vec<[f32; 2]>,
    /// How far (degrees) the eyes point to the left and up. This counts from
    /// what the face looks at, and the eyes stay there while the head moves.
    /// With `free_eyes` it counts from straight ahead of the head.
    #[serde(default)]
    pub gaze: Vec<[f32; 2]>,
    #[serde(default)]
    pub free_eyes: bool,
    /// Whether the face also blinks by itself, darts its eyes about, and lets
    /// its head drift.
    #[serde(default = "yes")]
    pub blinks: bool,
    #[serde(default = "yes")]
    pub darts: bool,
    #[serde(default = "yes")]
    pub drifts: bool,
}

/// The value of `curve` at place `at`, between two of its values.
pub fn sample(curve: &[f32], at: f32) -> f32 {
    let last = curve.len().saturating_sub(1);
    let from = (at.max(0.0) as usize).min(last);
    let (Some(a), Some(b)) = (curve.get(from), curve.get((from + 1).min(last))) else {
        return 0.0;
    };
    a + (b - a) * (at - from as f32).clamp(0.0, 1.0)
}

/// The same for a curve of several numbers. None for an empty curve.
pub fn sample_all<const N: usize>(curve: &[[f32; N]], at: f32) -> Option<[f32; N]> {
    let last = curve.len().checked_sub(1)?;
    let from = (at.max(0.0) as usize).min(last);
    let (a, b) = (curve[from], curve[(from + 1).min(last)]);
    let along = (at - from as f32).clamp(0.0, 1.0);
    Some(std::array::from_fn(|n| a[n] + (b[n] - a[n]) * along))
}

impl Take {
    pub fn parse(text: &str) -> Result<Take, String> {
        let take: Take = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if !(take.rate.is_finite() && take.rate >= 1.0) {
            return Err("a take needs a rate of at least 1".into());
        }
        if take.length() <= 0.0 {
            return Err("the take is empty".into());
        }
        Ok(take)
    }

    /// How long (seconds) it is.
    pub fn length(&self) -> f32 {
        let longest = (self.controls.values().map(Vec::len))
            .chain([self.head.len(), self.gaze.len()])
            .max();
        longest.unwrap_or(0).saturating_sub(1) as f32 / self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_is_read_between_its_values() {
        let take = Take::parse(
            r#"{"rate": 10, "controls": {"jaw_drop": [0, 1, 0]}, "head": [[0, 0, 0], [10, 0, 0]]}"#,
        )
        .unwrap();
        assert!((take.length() - 0.2).abs() < 1e-6);
        assert!((sample(&take.controls["jaw_drop"], 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(sample(&take.controls["jaw_drop"], 9.0), 0.0);
        assert_eq!(sample_all(&take.head, 0.5), Some([5.0, 0.0, 0.0]));
        assert!(take.blinks && !take.free_eyes);
    }

    #[test]
    fn an_empty_take_is_refused() {
        assert!(Take::parse(r#"{"rate": 10, "controls": {}}"#).is_err());
        assert!(Take::parse(r#"{"rate": 0, "controls": {"jaw_drop": [0, 1]}}"#).is_err());
    }
}
