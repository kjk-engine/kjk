//! Which muscles make a mouth of a given shape. `response.json` says what
//! each control does to the measures of the mouth. `Muscles::solve` finds the
//! strengths that come nearest to a shape and stay near those that a feeling
//! gives them already.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::lips::{GAP, MEASURES, Mouth};

/// How exactly each measure has to be met: the error that counts as one.
const FINE: Mouth = [
    0.014, 0.018, 0.022, 0.050, 0.022, 0.015, 0.060, 0.080, 0.080,
];
/// What a control's whole strength away from the feeling's counts as.
const HOLDS: f32 = 1.1;
const ROUNDS: usize = 60;
/// How much harder the jaw is to use while the teeth are held together, and
/// the share of the ordinary effort that the lower lip then takes. The lips
/// open in front of closed teeth for an S, while a vowel opens the jaw.
const TEETH_JAW: f32 = 6.0;
const TEETH_LIP: f32 = 0.7;
/// Muscles that do not work together in speech. Those that make the mouth
/// narrow stand against those that make it wide, and those that raise its
/// corners against the one that lowers them. Rounded lips with low corners or
/// a raised upper lip are the mouth of a small child who cries. Rounded lips
/// with a lowered lower lip are a square mouth that shows the lower teeth.
const OPPOSED: [(&[&str], &[&str]); 3] = [
    (
        &["lip_pucker", "lip_funneler", "lip_tightener"],
        &["lip_stretcher", "lip_corner_puller", "dimpler"],
    ),
    (&["lip_corner_puller"], &["lip_corner_depressor"]),
    (
        &["lip_pucker", "lip_funneler"],
        &[
            "lip_corner_depressor",
            "upper_lip_raiser",
            "lower_lip_depressor",
            "lip_suck",
        ],
    ),
];
/// What both sides at full strength count as, beyond taking away the gain
/// that they have from working against each other.
const AGAINST: f32 = 6.0;
/// How firmly a control keeps the strength that `solve` is told to give it.
const TOLD: f32 = 900.0;

#[derive(Debug, Deserialize)]
struct Table {
    /// The controls that speech uses, and what each does at full strength.
    controls: Vec<(String, Mouth)>,
    /// How hard it is to use a control: 1 is ordinary.
    #[serde(default)]
    effort: std::collections::BTreeMap<String, f32>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("response.json")).expect("the crate's own table")
    })
}

/// The controls that speech uses, by their names without sides.
pub fn names() -> impl Iterator<Item = &'static str> {
    table().controls.iter().map(|(name, _)| name.as_str())
}

/// How far (eye distances) `name` alone opens the lips at full strength.
pub fn opens(name: &str) -> f32 {
    (table().controls.iter())
        .find(|(control, _)| control == name)
        .map_or(1.0, |(_, does)| does[GAP].max(0.01))
}

pub struct Muscles {
    /// Column by column, in units of `FINE`.
    columns: Vec<Mouth>,
    /// The products of the columns, and how hard each control holds on.
    products: Vec<Vec<f32>>,
    holds: Vec<f32>,
    /// Where the jaw and the lower lip's own muscle are among the controls.
    jaw: Option<usize>,
    lip: Option<usize>,
    /// What it found last, where the next search begins.
    last: Vec<f32>,
}

impl Default for Muscles {
    fn default() -> Self {
        let table = table();
        let columns: Vec<Mouth> = (table.controls.iter())
            .map(|(_, does)| std::array::from_fn(|m| does[m] / FINE[m]))
            .collect();
        let dot = |a: &Mouth, b: &Mouth| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let place = |name: &str| names().position(|control| control == name);
        let mut products: Vec<Vec<f32>> = (columns.iter())
            .map(|a| columns.iter().map(|b| dot(a, b)).collect())
            .collect();
        for (one, other) in OPPOSED {
            for (a, b) in (one.iter()).flat_map(|a| other.iter().map(move |b| (*a, *b))) {
                if let (Some(a), Some(b)) = (place(a), place(b)) {
                    let both = products[a][b].max(0.0) + AGAINST;
                    products[a][b] = both;
                    products[b][a] = both;
                }
            }
        }
        Muscles {
            jaw: place("jaw_drop"),
            lip: place("lower_lip_depressor"),
            products,
            holds: (table.controls.iter())
                .map(|(name, _)| {
                    let effort = table.effort.get(name).copied().unwrap_or(1.0);
                    (HOLDS * effort).powi(2)
                })
                .collect(),
            last: vec![0.0; columns.len()],
            columns,
        }
    }
}

impl Muscles {
    /// What the strengths `of` do to the mouth.
    pub fn shape(&self, of: &[f32]) -> Mouth {
        let mut mouth = [0.0; MEASURES];
        for (column, strength) in self.columns.iter().zip(of) {
            for (m, out) in mouth.iter_mut().enumerate() {
                *out += column[m] * FINE[m] * strength;
            }
        }
        mouth
    }

    /// The strengths (0 to 1, one for each of `names`) that make `mouth` and
    /// stay near `felt`. `teeth` is how far the teeth are held together.
    /// `told` are controls with a strength of their own, and how much of it
    /// counts. The others then do the rest.
    pub fn solve(
        &mut self,
        mouth: &Mouth,
        felt: &[f32],
        teeth: f32,
        told: &[(&str, f32, f32)],
    ) -> &[f32] {
        let count = self.columns.len();
        let mut holds = self.holds.clone();
        let mut felt = felt.to_vec();
        for (name, strength, share) in told {
            if let Some(at) = names().position(|control| control == *name) {
                let firm = TOLD * share * share;
                felt[at] = (felt[at] * holds[at] + strength * firm) / (holds[at] + firm);
                holds[at] += firm;
            }
        }
        for (at, most) in [(self.jaw, TEETH_JAW), (self.lip, TEETH_LIP)] {
            if let Some(at) = at {
                holds[at] *= (1.0 + (most - 1.0) * teeth).powi(2);
            }
        }
        let wanted: Vec<f32> = (0..count)
            .map(|c| {
                let column = &self.columns[c];
                let toward: f32 = (0..MEASURES).map(|m| column[m] * mouth[m] / FINE[m]).sum();
                toward + holds[c] * felt.get(c).copied().unwrap_or(0.0)
            })
            .collect();
        for _ in 0..ROUNDS {
            for c in 0..count {
                let row = &self.products[c];
                let others: f32 = (row.iter().zip(&self.last))
                    .map(|(a, x)| a * x)
                    .sum::<f32>()
                    - row[c] * self.last[c];
                self.last[c] = ((wanted[c] - others) / (row[c] + holds[c])).clamp(0.0, 1.0);
            }
        }
        &self.last
    }
}
