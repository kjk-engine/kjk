//! Values that a picture lays over an area, from a ground file's
//! `[drawn_map]` table: where people walk, or where the wind drops sand. The
//! file's `vars` and its layers' `when` read them by name, beside the
//! measures.
//!
//! ```toml
//! [drawn_map]
//! # The picture, next to the file. Each colour channel is one value, from 0
//! # (black) to 1 (full).
//! picture = "ways.png"
//! # The game X and Y of the picture's first row and column, and its size.
//! corner = [80, 50]
//! size_m = [195, 115]
//! # The names of the red, green, blue and alpha channels, as many as are used.
//! names = ["ways", "lee"]
//! ```
//!
//! A value is blended between the picture's texels, and is 0 outside it. The
//! area's flora, its stamps and the `green` rule do not know these names.

use std::path::Path;

use bevy::prelude::*;
use serde::Deserialize;

use crate::flora_rules::Names;
use crate::line_map::read_picture;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DrawnMapToml {
    picture: String,
    corner: [f32; 2],
    size_m: [f32; 2],
    names: Vec<String>,
}

/// A ground file's `[drawn_map]`.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnMap {
    corner: Vec2,
    /// Texels a metre along X and Y.
    per_m: Vec2,
    size: UVec2,
    texels: Vec<u8>,
    /// Each named channel's slot in the rules' values (`Names`).
    slots: Vec<usize>,
}

impl DrawnMap {
    /// The table `table` of the ground file in `folder`. Its names are added
    /// to `names`.
    pub(crate) fn read(
        table: DrawnMapToml,
        folder: &Path,
        names: &mut Names,
    ) -> Result<DrawnMap, String> {
        if !table.corner.iter().all(|v| v.is_finite()) {
            return Err("`[drawn_map]`: `corner` is two finite numbers".into());
        }
        if !table.size_m.iter().all(|v| v.is_finite() && *v > 0.0) {
            return Err("`[drawn_map]`: `size_m` is over 0".into());
        }
        if !(1..=4).contains(&table.names.len()) {
            return Err("`[drawn_map]`: `names` has 1 to 4 names".into());
        }
        let mut slots = Vec::new();
        for name in &table.names {
            let word = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !word {
                return Err(format!(
                    "`[drawn_map]`: `{name}` is not a name a rule can read"
                ));
            }
            if names.knows(name) {
                return Err(format!("`[drawn_map]`: the name `{name}` is taken"));
            }
            slots.push(names.define(name));
        }
        let (size, texels) = read_picture("[drawn_map]", &folder.join(&table.picture))?;
        Ok(DrawnMap {
            corner: Vec2::from_array(table.corner),
            per_m: size.as_vec2() / Vec2::from_array(table.size_m),
            size,
            texels,
            slots,
        })
    }

    /// Writes the values at `at` (game space) into the rules' `slots`.
    pub(crate) fn fill(&self, slots: &mut [f32], at: Vec2) {
        let p = (at - self.corner) * self.per_m;
        if p.cmplt(Vec2::ZERO).any() || p.cmpgt(self.size.as_vec2()).any() {
            return;
        }
        let p = p - 0.5;
        let (low, part) = (p.floor(), p - p.floor());
        let texel = |dx: f32, dy: f32, channel: usize| {
            let most = self.size.as_vec2() - 1.0;
            let q = (low + Vec2::new(dx, dy)).clamp(Vec2::ZERO, most).as_uvec2();
            self.texels[(q.y * self.size.x + q.x) as usize * 4 + channel] as f32 / 255.0
        };
        for (channel, slot) in self.slots.iter().enumerate() {
            let row = |dy: f32| texel(0.0, dy, channel).lerp(texel(1.0, dy, channel), part.x);
            slots[*slot] = row(0.0).lerp(row(1.0), part.y);
        }
    }
}
