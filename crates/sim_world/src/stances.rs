//! Stance-set metadata and ID codec helpers shared across `sim` and combat crates.

use bevy_ecs::prelude::Resource;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::motion::AnimTable;
use crate::saber::SaberRules;
use crate::skeleton::StanceSets;

/// A fighter as the sets' table reads it: its template, its tag, and
/// whether it is a seat's own character.
pub type Named<'a> = (&'a str, &'a str, bool);

/// A seat's own character, which has no template and no tag of its own.
pub const SEAT: Named<'static> = ("", "", true);

/// A fighter that is neither a seat's own character nor an object.
pub const NOBODY: Named<'static> = ("", "", false);

/// The stance sets the fighters play: `anims`'s under MDA, and none
/// under JA's rules or in a level without sets.
#[inline]
pub fn playing(rules: SaberRules, anims: &AnimTable) -> Option<&StanceSets> {
    anims
        .stances()
        .filter(|sets| rules.stance_sets() && !sets.is_empty())
}

/// The first frame the stance sets lend to `anims`'s skeleton, which is the
/// skeleton's count of its own frames. A level whose skeleton lends no
/// frames, or that has no skeleton, has no lent frame, and this is
/// `i32::MAX`.
#[inline]
pub fn first_lent(anims: &AnimTable) -> i32 {
    anims
        .skeleton()
        .filter(|skeleton| skeleton.frame_count() > skeleton.own_frame_count())
        .map_or(i32::MAX, |skeleton| skeleton.own_frame_count() as i32)
}

/// The first frame past `anims`'s skeleton's own frames, which is the
/// skeleton's count of its own frames, lent frames or not. A level without
/// a skeleton owns no frame, and this is 0.
#[inline]
pub fn own_frames(anims: &AnimTable) -> i32 {
    anims
        .skeleton()
        .map_or(0, |skeleton| skeleton.own_frame_count() as i32)
}

/// The stance sets a world under `rules` with `anims` plays, each by its name
/// and its digest: `anims`'s under MDA, and none under JA's rules.
pub fn played_ids(rules: SaberRules, anims: &AnimTable) -> Vec<(String, [u8; 32])> {
    playing(rules, anims).map_or_else(Vec::new, StanceSets::ids)
}

/// Writes the names and digests of stance sets (`played_ids`), as a save
/// and a recording carry them: their count in a byte, then each name and
/// digest. A level holds at most `MAX_SETS` sets, which fits the byte.
pub fn write_ids(out: &mut Writer, ids: &[(String, [u8; 32])]) {
    out.u8(u8::try_from(ids.len()).expect("a level holds at most MAX_SETS stance sets"));
    for (name, digest) in ids {
        out.string(name);
        out.bytes(digest);
    }
}

/// Reads what `write_ids` wrote.
pub fn read_ids(input: &mut ByteReader) -> Result<Vec<(String, [u8; 32])>, DecodeError> {
    let count = input.u8()?;
    (0..count)
        .map(|_| Ok((input.string()?, input.array()?)))
        .collect()
}

/// The set a fighter named `who` is made with under `rules` with `anims`.
/// Under MDA in a level with sets it is the fighter's table row's set.
/// Otherwise it is 0.
#[inline]
pub fn made_with(rules: SaberRules, anims: &AnimTable, (template, tag, player): Named) -> u8 {
    playing(rules, anims).map_or(0, |sets| sets.row_for(template, tag, player))
}

/// Lightweight template lookup for dynamically spawned objects without
/// exposing `sim::Instances` to extracted combat crates.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct InstanceNames {
    pub placed_len: usize,
    pub made_templates: Vec<String>,
}

impl InstanceNames {
    /// Returns `(template, tag, false)` for an object entity using its facts
    /// when present or its spawned template fallback when absent.
    #[inline]
    pub fn object_named<'a>(&'a self, object: &'a crate::object::Object) -> Named<'a> {
        if let Some(facts) = object.facts.as_deref() {
            (facts.template.as_str(), facts.tag.as_str(), false)
        } else if let Some(at) = (object.index as usize).checked_sub(self.placed_len)
            && let Some(template) = self.made_templates.get(at)
        {
            (template.as_str(), template.as_str(), false)
        } else {
            ("", "", false)
        }
    }
}
