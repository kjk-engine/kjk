//! `lighting/kinds.toml`: changed kinds of light fittings, in the layout of
//! kjk's own `data/lights/<game>.toml`. A kind is a glowing texture on
//! rooms or on placeables. It says how strong its lights are, how far they
//! reach, their colour and their cone, or that it is no lamp. A kind has no
//! name. Two kinds are the same kind when they have the same texture
//! (compared without case) and the same `on` (decision D19).
//!
//! ```toml
//! schema_version = 1
//!
//! [[kind]]
//! texture = "plc_comppnl2"
//! on = "placeable"
//! form = "faint"
//! colour = [1.0, 1.0, 1.0]
//! reach = 3.0
//! strength = 0.5
//! cone = 0.2
//! tint = true
//!
//! [[kind]]
//! texture = "plc_bed1"
//! on = "placeable"
//! lamp = false
//! ```
//!
//! The fields are those that `game_render::fitted_lights` reads.

use serde::{Deserialize, Serialize};

use crate::area::Fixture;
use crate::fields::{Fields, Out, check_resref, finite, push_tables, tables};

/// The forms a kind's lights may take.
pub const FORMS: [&str; 6] = ["point", "panel", "down", "strip", "faint", "glows"];

/// How the lights of a kind that is a lamp shine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shine {
    /// One of [`FORMS`].
    pub form: String,
    pub colour: [f32; 3],
    pub reach: f32,
    pub strength: f32,
    pub cone: f32,
    pub line: bool,
    pub gather: bool,
    pub off: Option<f32>,
    /// `lamps = "bright"`.
    pub bright: bool,
    pub longest: Option<f32>,
    pub tint: bool,
    pub always: bool,
    pub grow: bool,
    pub dark: bool,
    pub lift: Option<f32>,
    pub door: bool,
}

/// One `[[kind]]` entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightKind {
    /// The glowing texture, lowercase.
    pub texture: String,
    pub on: Fixture,
    /// How it shines, or `None` for a kind that is no lamp.
    pub shine: Option<Shine>,
    /// Why the kind was changed, as the PR's `KindEdit` wrote it, or empty.
    /// `cargo xtask publish-lights` keeps it. It does not change how the
    /// kind shines, so [`kinds_digest`] leaves it out.
    pub reason: String,
}

/// What identifies a kind: its texture and its fixture.
pub type KindKey = (String, Fixture);

impl LightKind {
    pub fn key(&self) -> KindKey {
        (self.texture.clone(), self.on)
    }

    /// The kind as a person names it, such as `plc_bed1 (placeable)`.
    pub fn label(&self) -> String {
        format!("{} ({})", self.texture, self.on.word())
    }

    const FIELDS: &'static [&'static str] = &[
        "texture", "on", "lamp", "form", "colour", "reach", "strength", "cone", "line", "gather",
        "off", "lamps", "longest", "tint", "always", "grow", "dark", "lift", "door", "reason",
    ];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<LightKind, String> {
        fields.only(LightKind::FIELDS)?;
        let texture = fields.text("texture")?.to_ascii_lowercase();
        let on = Fixture::read(fields, owner)?;
        let shine = match fields.opt_flag("lamp")?.unwrap_or(true) {
            false => None,
            true => {
                let flag = |key: &str| fields.opt_flag(key).map(|flag| flag.unwrap_or(false));
                let bright = match fields.opt_text("lamps")?.as_deref() {
                    None => false,
                    Some("bright") => true,
                    Some(other) => {
                        return Err(format!("{owner}: its lamps {other:?} is not \"bright\""));
                    }
                };
                Some(Shine {
                    form: fields.text("form")?,
                    colour: fields.numbers("colour")?,
                    reach: fields.number("reach")?,
                    strength: fields.number("strength")?,
                    cone: fields.opt_number("cone")?.unwrap_or(0.0),
                    line: flag("line")?,
                    gather: flag("gather")?,
                    off: fields.opt_number("off")?,
                    bright,
                    longest: fields.opt_number("longest")?,
                    tint: flag("tint")?,
                    always: flag("always")?,
                    grow: flag("grow")?,
                    dark: flag("dark")?,
                    lift: fields.opt_number("lift")?,
                    door: flag("door")?,
                })
            }
        };
        let reason = fields.opt_text("reason")?.unwrap_or_else(String::new);
        Ok(LightKind {
            texture,
            on,
            shine,
            reason,
        })
    }

    fn write(&self) -> Out {
        let out = Out::default()
            .text("texture", &self.texture)
            .text("on", self.on.word());
        let out = match &self.shine {
            None => out.flag("lamp", false),
            Some(shine) => Self::write_shine(out, shine),
        };
        out.some(!self.reason.is_empty(), |out| {
            out.text("reason", &self.reason)
        })
    }

    fn write_shine(out: Out, shine: &Shine) -> Out {
        let mut out = out
            .text("form", &shine.form)
            .numbers("colour", &shine.colour)
            .number("reach", shine.reach)
            .number("strength", shine.strength)
            .some(shine.cone != 0.0, |out| out.number("cone", shine.cone))
            .some(shine.bright, |out| out.text("lamps", "bright"));
        for (key, number) in [
            ("off", shine.off),
            ("longest", shine.longest),
            ("lift", shine.lift),
        ] {
            if let Some(number) = number {
                out = out.number(key, number);
            }
        }
        for (key, flag) in [
            ("line", shine.line),
            ("gather", shine.gather),
            ("tint", shine.tint),
            ("always", shine.always),
            ("grow", shine.grow),
            ("dark", shine.dark),
            ("door", shine.door),
        ] {
            out = out.some(flag, |out| out.flag(key, true));
        }
        out
    }

    fn check(&self) -> Result<(), String> {
        let owner = format!("the kind {}", self.label());
        check_resref(&owner, "texture", &self.texture, crate::RESREF_LEN)?;
        let Some(shine) = &self.shine else {
            return Ok(());
        };
        if !FORMS.contains(&shine.form.as_str()) {
            return Err(format!(
                "{owner}: its form {:?} is not one of {}",
                shine.form,
                FORMS.join(", ")
            ));
        }
        finite(&owner, "colour", &shine.colour)?;
        finite(&owner, "reach", &[shine.reach])?;
        finite(&owner, "strength", &[shine.strength])?;
        finite(&owner, "cone", &[shine.cone])?;
        let optional = [shine.off, shine.longest, shine.lift].map(|number| number.unwrap_or(0.0));
        finite(&owner, "numbers", &optional)?;
        let at_least_0 = shine.colour.iter().chain([&shine.strength, &shine.cone]);
        match shine.reach > 0.0 && at_least_0.into_iter().all(|number| *number >= 0.0) {
            true => Ok(()),
            false => Err(format!(
                "{owner}: its reach must be above 0, and its colour, strength and cone at least 0"
            )),
        }
    }
}

/// One `lighting/kinds.toml` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KindsFile {
    pub kinds: Vec<LightKind>,
}

impl KindsFile {
    /// Reads and checks the text of a kinds file, once. Two entries of the
    /// same kind are refused.
    pub fn parse(text: &str) -> Result<KindsFile, String> {
        let document = crate::fields::document(text)?;
        Fields::new(document.as_table(), "the file").only(&["schema_version", "kind"])?;
        let mut kinds = Vec::new();
        for (index, table) in tables(&document, "kind")?.into_iter().enumerate() {
            let owner = format!("kind number {}", index + 1);
            kinds.push(LightKind::read(&Fields::new(table, owner.clone()), &owner)?);
        }
        let file = KindsFile { kinds };
        file.check()?;
        Ok(file)
    }

    /// Refuses a bad value and two entries of the same kind.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        for kind in &self.kinds {
            kind.check()?;
            if !seen.insert(kind.key()) {
                return Err(format!("the kind {} is listed twice", kind.label()));
            }
        }
        Ok(())
    }

    /// The file's text. Every number reads back to the same bits.
    pub fn write(&self) -> String {
        let mut document = crate::fields::new_document();
        push_tables(
            &mut document,
            "kind",
            self.kinds.iter().map(|kind| kind.write().0),
        );
        document.to_string()
    }
}

/// A digest of `kinds`, for the cache of fitted lights. Kinds never change
/// the simulation, so no simulation digest covers them.
pub fn kinds_digest(kinds: &[LightKind]) -> [u8; 32] {
    let mut digest = crate::fields::Digest::new("kjk-level-data-kinds-v1");
    digest.count(kinds.len());
    for kind in kinds {
        let shown = LightKind {
            reason: String::new(),
            ..kind.clone()
        };
        digest.text(&shown.write().0.to_string());
    }
    digest.finish()
}
