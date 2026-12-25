//! What the hands hold, and the shapes of it.

use std::sync::Arc;

use glam::{Affine3A, Vec3};

use asset_odyssey::model::{ModelIr, Refusal};
use serde::{Deserialize, Serialize};

use body_motion::kit;

use crate::figure::{Side, affine};
use crate::source::Install;

/// What a clip was made to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    Nothing,
    Baton,
    Single,
    Staff,
    Dual,
    Pistol,
    Pistols,
    Rifle,
    Heavy,
}

impl Held {
    pub const ARMED: [Held; 8] = [
        Held::Baton,
        Held::Single,
        Held::Staff,
        Held::Dual,
        Held::Pistol,
        Held::Pistols,
        Held::Rifle,
        Held::Heavy,
    ];

    /// The model that the audit puts in the hand. Both games have it.
    pub fn model(self) -> Option<&'static str> {
        Some(match self {
            Held::Nothing => return None,
            Held::Baton => "w_stunbaton_001",
            Held::Single | Held::Dual => "w_lghtsbr_001",
            Held::Staff => "w_dblsbr_001",
            Held::Pistol | Held::Pistols => "w_blstrpstl_001",
            Held::Rifle => "w_blstrrfl_001",
            Held::Heavy => "w_rptnblstr_001",
        })
    }

    pub fn hands(self) -> &'static [Side] {
        match self {
            Held::Nothing => &[],
            Held::Dual | Held::Pistols => &[Side::Right, Side::Left],
            _ => &[Side::Right],
        }
    }

    /// Whether the other hand may hold the weapon too.
    pub fn two_handed(self) -> bool {
        matches!(
            self,
            Held::Single | Held::Staff | Held::Rifle | Held::Heavy | Held::Pistol | Held::Baton
        )
    }

    /// The number of KOTOR's ready stance with it (`g<number>r1`).
    pub fn wield(self) -> u8 {
        match self {
            Held::Nothing => 8,
            Held::Baton => 1,
            Held::Single => 2,
            Held::Staff => 3,
            Held::Dual => 4,
            Held::Pistol => 5,
            Held::Pistols => 6,
            Held::Rifle => 7,
            Held::Heavy => 9,
        }
    }
}

/// A weapon's shape in its own space: the hand's weapon node is its origin.
pub struct Weapon {
    pub name: String,
    pub shape: Arc<kit::Weapon>,
    /// Each blade from its hilt to its tip.
    pub blades: Vec<[Vec3; 2]>,
    pub triangles: Vec<[Vec3; 3]>,
    /// Points of its surface, none nearer than `APART` to another one.
    pub points: Vec<Vec3>,
}

/// How far apart the points of a weapon are that are measured against the
/// body (metres).
const APART: f32 = 0.02;

impl Weapon {
    pub fn load(install: &Install, name: &str) -> Result<Weapon, String> {
        let gun = name.contains("blstr");
        Ok(Weapon::of(name, &install.need(name)?, gun))
    }

    /// `gun` says that it is held by a gun's grip.
    pub fn of(name: &str, ir: &ModelIr, gun: bool) -> Weapon {
        let mut blades: Vec<[Vec3; 2]> = Vec::new();
        for (_, refusal) in &ir.refusals {
            let Refusal::SaberBlade { node, bounds, .. } = refusal else {
                continue;
            };
            let node = affine(&ir.nodes[*node].world);
            let line = [0.0, bounds[5]].map(|z| node.transform_point3(Vec3::new(0.0, 0.0, z)));
            if !blades.iter().any(|b| b[1].distance(line[1]) < 0.05) {
                blades.push(line);
            }
        }
        let mut triangles = kit::triangles(ir);
        // The game holds a double-bladed hilt by its middle.
        if let [first, second, ..] = blades.as_slice()
            && (first[1] - first[0]).dot(second[1] - second[0]) < 0.0
        {
            let middle = (first[0] + second[0]) / 2.0;
            triangles
                .iter_mut()
                .flatten()
                .chain(blades.iter_mut().flatten())
                .for_each(|p| *p -= middle);
        }
        Weapon {
            name: name.to_string(),
            shape: Arc::new(kit::Weapon::new(&triangles, gun)),
            blades,
            points: body_motion::near::points(&triangles, APART),
            triangles,
        }
    }

    /// The distance from the weapon, which hangs at `node`, to `p`.
    pub fn distance(&self, node_inverse: &Affine3A, p: Vec3) -> f32 {
        self.shape.field.at(node_inverse.transform_point3(p))
    }
}
