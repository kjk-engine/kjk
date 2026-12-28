//! A kind of tree, as its settings file (`crowns/kinds/<kind>.toml`) gives it.

use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Kind {
    pub grow: Grow,
    pub twig: TwigShape,
    pub leaf: Leaf,
    pub wood: WoodLook,
    pub wind: Wind,
}

/// How the thin branches grow (`grow`).
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grow {
    /// How many twigs stand on one square metre of the crown's sheets, or on
    /// one cubic metre of a crown that has a shape.
    pub twigs: f32,
    /// How far from its sheet a twig may stand, in metres.
    pub spread_m: f32,
    /// The least distance between two twigs, in metres.
    pub apart_m: f32,
    /// The length of one step of a growing branch, in metres.
    pub step_m: f32,
    /// Branches leave only arms that are thinner than this, in metres.
    pub from_radius_m: f32,
    /// The radius of the thinnest wood, in metres.
    pub thin_m: f32,
    /// How the wood gets thicker where branches meet. 2 keeps its area.
    pub pipe: f32,
    /// How much a branch goes on in its own way, from 0 to 1.
    pub straight: f32,
    /// How much a branch wanders, from 0 to 1.
    pub wander: f32,
    /// How far a long branch sags, as a share of its length.
    pub sag: f32,
    /// How far each piece of a branch sets off to the side, as a share of its
    /// step.
    pub crook: f32,
    /// The longest a thin branch runs without a twig, in metres.
    pub bare_m: f32,
    /// How much lower the upper half of the crown stands than its shape says,
    /// as a share of its height.
    pub settle: f32,
}

impl Default for Grow {
    fn default() -> Grow {
        Grow {
            twigs: 5.0,
            spread_m: 0.25,
            apart_m: 0.12,
            step_m: 0.14,
            from_radius_m: 0.30,
            thin_m: 0.004,
            pipe: 2.3,
            straight: 0.45,
            wander: 0.35,
            sag: 0.04,
            crook: 0.25,
            bare_m: 0.4,
            settle: 0.0,
        }
    }
}

/// The most different twigs of a kind.
pub const MODELS_MOST: u32 = 16;

/// The twigs that are repeated over the crown.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TwigShape {
    /// How many different ones there are.
    pub models: u32,
    pub seed: u64,
    pub length_m: f32,
    pub radius_m: f32,
    /// How the leaves stand: 1 for single leaves, or the number of leaflets
    /// of one fan.
    pub fan: u32,
    /// How far a leaf stands off its twig, in degrees.
    pub angle_deg: f32,
    pub thorns: u32,
    pub thorn_m: f32,
    /// How much the sizes of the twigs differ.
    pub vary: f32,
}

impl Default for TwigShape {
    fn default() -> TwigShape {
        TwigShape {
            models: 6,
            seed: 1,
            length_m: 0.36,
            radius_m: 0.0035,
            fan: 1,
            angle_deg: 55.0,
            thorns: 5,
            thorn_m: 0.022,
            vary: 0.25,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Leaf {
    pub length_m: f32,
    /// Its width, as a share of its length.
    pub width: f32,
    /// How much of its length is a stalk.
    pub stalk: f32,
    /// How far along it is widest, from 0 to 1.
    pub widest: f32,
    /// How far its two halves are folded up, in degrees.
    pub fold_deg: f32,
    /// How far its tip hangs, as a share of its length.
    pub droop: f32,
    /// Its colours as a painter picks them (sRGB, 0 to 1): the upper side,
    /// the lower side and the light that shines through.
    pub upper: [f32; 3],
    pub lower: [f32; 3],
    pub through: [f32; 3],
    /// A second colour that some twigs take, and how many of them.
    pub other: [f32; 3],
    pub other_share: f32,
    /// The size of the patches over the crown in which more or fewer leaves
    /// take it, in metres. 0 for the same share everywhere.
    pub other_patch_m: f32,
    /// How much more often it stands where the crown sees the sky, from 0 for
    /// everywhere alike to about 1.
    pub other_sun: f32,
    /// The light that shines through a leaf of that colour. Without it, it is
    /// a redder `through`.
    pub other_through: Option<[f32; 3]>,
    /// How much the colour differs from leaf to leaf.
    pub vary: f32,
    pub shine: f32,
    pub roughness: f32,
}

impl Default for Leaf {
    fn default() -> Leaf {
        Leaf {
            length_m: 0.105,
            width: 0.42,
            stalk: 0.10,
            widest: 0.55,
            fold_deg: 24.0,
            droop: 0.16,
            upper: [0.36, 0.40, 0.20],
            lower: [0.47, 0.50, 0.34],
            through: [0.72, 0.74, 0.20],
            other: [0.50, 0.44, 0.20],
            other_share: 0.18,
            other_patch_m: 0.0,
            other_sun: 0.0,
            other_through: None,
            vary: 0.16,
            shine: 0.35,
            roughness: 0.5,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WoodLook {
    /// sRGB, from 0 to 1: a branch where it leaves its arm, and a twig.
    pub thick: [f32; 3],
    pub thin: [f32; 3],
    pub thorn: [f32; 3],
}

impl Default for WoodLook {
    fn default() -> WoodLook {
        WoodLook {
            thick: [0.50, 0.44, 0.36],
            thin: [0.36, 0.29, 0.22],
            thorn: [0.20, 0.15, 0.12],
        }
    }
}

/// How far each part gives way in a full gust.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wind {
    /// The turn of the tree's own arms at their tips, in degrees. They move
    /// much more slowly than the branches.
    pub arm_deg: f32,
    /// The turn of a branch that is 1 m long and as thick as it should be for
    /// that, in degrees. A longer branch turns more.
    pub branch_deg: f32,
    pub twig_deg: f32,
    pub leaf_deg: f32,
}

impl Default for Wind {
    fn default() -> Wind {
        Wind {
            arm_deg: 1.0,
            branch_deg: 1.6,
            twig_deg: 7.0,
            leaf_deg: 16.0,
        }
    }
}

impl Kind {
    pub fn parse(text: &str) -> Result<Kind, String> {
        let kind: Kind = toml::from_str(text).map_err(|why| why.to_string())?;
        if kind.twig.models > MODELS_MOST {
            return Err(format!("it has more than {MODELS_MOST} models of a twig"));
        }
        Ok(kind)
    }
}
