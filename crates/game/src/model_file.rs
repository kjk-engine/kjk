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

/// Optional explicit LOD model stems from `[lod]` in `models/<base>.toml`,
/// used when `<base>` is longer than 11 characters (so `<base>_lod1` would
/// exceed Odyssey's 16-character ResRef limit) or when a mod chooses custom
/// LOD names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LodNames {
    pub lod1: Option<String>,
    pub lod2: Option<String>,
}

/// Strips a `_lod1` or `_lod2` suffix from a model stem (case-insensitively),
/// returning the lowercase base stem.
pub fn base_model_name(model: &str) -> String {
    let lower = model.to_ascii_lowercase();
    for suffix in ["_lod1", "_lod2"] {
        if let Some(stem) = lower.strip_suffix(suffix)
            && !stem.is_empty()
        {
            return stem.to_string();
        }
    }
    lower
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

pub fn parse_lod(text: &str) -> LodNames {
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return LodNames::default();
    };
    let Some(table) = doc.get("lod").and_then(|item| item.as_table()) else {
        return LodNames::default();
    };
    let read_name = |key: &str| {
        table
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s.len() <= 16)
    };
    LodNames {
        lod1: read_name("lod1"),
        lod2: read_name("lod2"),
    }
}

fn owned_by_mod(resolver: &Resolver, model: &str, owner: &str) -> bool {
    let Some(found) = resolver.find(model, ResType::MDL) else {
        return false;
    };
    found.layer.name == format!("mod/{owner}/override")
        || found.layer.name == format!("mod/{owner}")
}

pub fn load(resolver: &Resolver, model: &str) -> Option<Settings> {
    let name = model.to_ascii_lowercase();
    let base = base_model_name(&name);
    let (owner, bytes) = resolver
        .mod_file(&format!("models/{name}.toml"))
        .or_else(|| {
            (base != name)
                .then(|| resolver.mod_file(&format!("models/{base}.toml")))
                .flatten()
        })?;
    if !owned_by_mod(resolver, &name, &owner)
        && !(base != name && owned_by_mod(resolver, &base, &owner))
    {
        return None;
    }
    parse(std::str::from_utf8(&bytes.ok()?).ok()?)
}

pub fn load_lod_names(resolver: &Resolver, model: &str) -> LodNames {
    let base = base_model_name(model);
    let Some((owner, bytes)) = resolver.mod_file(&format!("models/{base}.toml")) else {
        return LodNames::default();
    };
    let Ok(bytes) = bytes else {
        return LodNames::default();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return LodNames::default();
    };
    let mut names = parse_lod(text);
    let base_owned = owned_by_mod(resolver, &base, &owner);
    if let Some(ref lod1) = names.lod1
        && !base_owned
        && !owned_by_mod(resolver, lod1, &owner)
    {
        names.lod1 = None;
    }
    if let Some(ref lod2) = names.lod2
        && !base_owned
        && !owned_by_mod(resolver, lod2, &owner)
    {
        names.lod2 = None;
    }
    names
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
