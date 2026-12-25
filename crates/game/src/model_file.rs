//! Client-only facial animation settings from the mod that supplied the MDL.
//! All changes are on private copies, after the rigid rest corrections.
use std::sync::Arc;

use asset_odyssey::{anim::AnimationIr, model::ModelIr};
use bevy::math::Quat;
use fmt_odyssey::ResType;
use vfs::resolver::Resolver;

#[derive(Clone, Copy, Default)]
pub struct Settings {
    pub eyelids: Option<LidGain>,
    pub speech: bool,
}

#[derive(Clone, Copy)]
pub struct LidGain {
    gain: f32,
    cap: f32,
}

pub fn parse(text: &str) -> Option<Settings> {
    let doc = text.parse::<toml_edit::DocumentMut>().ok()?;
    let eyelids = doc.get("eyelids").and_then(|item| {
        let table = item.as_table()?;
        let gain = crate::look_file::number(table, "gain")?;
        let degrees = crate::look_file::number(table, "max_turn")?;
        ((1.0..=2.0).contains(&gain) && (0.0..=60.0).contains(&degrees)).then_some(LidGain {
            gain,
            cap: degrees.to_radians(),
        })
    });
    let speech = doc
        .get("speech")
        .and_then(|s| s.get("coarticulation"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Some(Settings { eyelids, speech })
}

pub fn load(resolver: &Resolver, model: &str) -> Option<Settings> {
    let name = model.to_ascii_lowercase();
    let (owner, bytes) = resolver.mod_file(&format!("models/{name}.toml"))?;
    let layer = &resolver.find(&name, ResType::MDL)?.layer.name;
    if layer != &format!("mod/{owner}/override") && layer != &format!("mod/{owner}") {
        return None;
    }
    parse(std::str::from_utf8(&bytes.ok()?).ok()?)
}

impl LidGain {
    pub fn new(gain: f32, max_turn_deg: f32) -> Option<Self> {
        ((1.0..=2.0).contains(&gain) && (0.0..=60.0).contains(&max_turn_deg)).then_some(Self {
            gain,
            cap: max_turn_deg.to_radians(),
        })
    }

    /// Preserve both the axis and any authored motion already past contact.
    pub fn turn(self, rest: [f32; 4], key: [f32; 4]) -> [f32; 4] {
        let rest = Quat::from_array(rest);
        let key_q = Quat::from_array(key);
        if !rest.is_normalized() || !key_q.is_normalized() {
            return key;
        }
        let delta = rest.inverse() * key_q;
        let delta = if delta.w < 0.0 { -delta } else { delta };
        let angle = 2.0 * delta.xyz().length().atan2(delta.w);
        let target = (angle * self.gain).min(self.cap);
        if angle <= 1e-5 || target <= angle {
            return key;
        }
        (rest * Quat::from_axis_angle(delta.xyz().normalize(), target))
            .normalize()
            .to_array()
    }
}

pub fn lids(clip: &Arc<AnimationIr>, model: &ModelIr, gain: Option<LidGain>) -> Arc<AnimationIr> {
    let mut result = Arc::clone(clip);
    if let Some(gain) = gain {
        for (i, track) in clip.tracks.iter().enumerate() {
            if track.orientations.is_empty()
                || !(track.node.eq_ignore_ascii_case("eyellid")
                    || track.node.eq_ignore_ascii_case("eyerlid"))
            {
                continue;
            }
            if let Some(node) = model
                .nodes
                .iter()
                .find(|n| n.name.eq_ignore_ascii_case(&track.node))
            {
                for (_, key) in &mut Arc::make_mut(&mut result).tracks[i].orientations {
                    *key = gain.turn(node.rotation, *key);
                }
            }
        }
    }
    result
}
