//! What the cloth solver makes of a body's garments (`Profile`), for the
//! second audit of `docs/research/2026-12-01-loose-parts-audit-2.md`.
//!
//! Each particle of a sheet belongs to one garment, and each garment has one
//! class. The class decides every value that the substep reads about a
//! garment (`Values`). A garment is one tree of loose bones, or a sheet's
//! skirt in a legs mesh, together with the class its particles behave as.
//! A tree whose particles behave as two classes, such as a flap with a few
//! particles carried too little by its swinging bones, is two garments, so
//! that the print shows it.

use std::fmt::Write;

/// The kind of garment a particle behaves as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Carried by half or more by a cape's bones.
    Cape,
    /// Carried by half or more by the bones of a garment that is neither a
    /// cape nor a robe skirt.
    Flap,
    /// A KOTOR 2 robe's skirt, and any other particle that is neither of a
    /// cape, of a flap nor of a legs skirt.
    RobeSkirt,
    /// A skirt in a legs mesh (`Sheet::hangs`): KOTOR 1's Jedi robes and
    /// Darth Nihilus's robe.
    LegsSkirt,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Cape => "cape",
            Class::Flap => "flap",
            Class::RobeSkirt => "robe skirt",
            Class::LegsSkirt => "legs skirt",
        }
    }

    /// The values of a garment of this class.
    pub fn values(self) -> Values {
        let (cape, flap) = (self == Class::Cape, self == Class::Flap);
        let legs = self == Class::LegsSkirt;
        // Temporary switch for the audit's step 7: `skirt_apart` takes the
        // untangle pull off a robe skirt and keeps its edges apart instead.
        let apart = self == Class::RobeSkirt && crate::switches::on("skirt_apart");
        Values {
            lift: if flap { FLAP_LIFT } else { 1.0 },
            self_collision: !flap,
            edge_separation: cape || flap || apart,
            untangle_pull: self == Class::RobeSkirt && !apart,
            fold_damping: if legs { FOLD_DAMPING } else { 0.0 },
            floor_follows_skin: legs,
            one_sided_body: cape || flap,
            drawn_limbs: cape,
        }
    }
}

/// The share of the air's lift that a flap feels. With all of it, the
/// wind held Revan's front flap out sideways in a stiff slant.
const FLAP_LIFT: f32 = 0.1;

/// The damping coefficient β of a legs skirt's folds (seconds). Its folds
/// held between particles on the legs rang against the edges' hard limit.
const FOLD_DAMPING: f32 = 0.3;

/// What the substep reads about a garment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values {
    /// The share of the air's lift that the garment feels.
    pub lift: f32,
    /// Whether the garment's particles keep off the cloth. Without it they
    /// still keep off the body, and the cloth still keeps off them. Revan's
    /// flap, 8 cm triangles 1.2 cm thick between his legs, was held out
    /// stiffly by the cloth and thrown about in his flips.
    pub self_collision: bool,
    /// Whether the garment's edges keep `Fabric::fold` apart from the
    /// cloth's other edges (`Cloth::separate_edges`). Kept apart, a legs
    /// skirt's corners sank into the legs far more often.
    pub edge_separation: bool,
    /// Whether the garment's particles in a crossing are pulled toward their
    /// skinned places (`Fabric::untangle`). Without the pull, the KOTOR 2
    /// robe's front panel tucked behind the legs. The crossings are found
    /// once a frame and come undone within the frame, so the pull switched
    /// on and off at the frame rate and shook Darth Nihilus's cape and
    /// Revan's front flap. A legs skirt's skinned places blend a leg and a
    /// place hanging from the anchor and lie far from the flying cloth.
    /// Pulled, the KOTOR 1 robe shook more and kept no stiller at rest.
    pub untangle_pull: bool,
    /// The damping of the garment's folds where a corner hangs from the
    /// legs (`Pattern::hangs`).
    pub fold_damping: f32,
    /// Whether the floor drops under a particle that hangs from the legs
    /// to where its leg is, by up to a stair.
    pub floor_follows_skin: bool,
    /// Whether the garment keeps off a part of the body only on the side
    /// where its skinned place lies (`on_own_side`). A cape thrown over the
    /// head in a front flip otherwise stayed draped over the head and the
    /// chest. It now falls back through the body.
    pub one_sided_body: bool,
    /// Whether the garment keeps off the limbs as they are drawn and meets
    /// the hands (`Part::drawn`), and its edges keep off the arms. A cape
    /// thrown over a shoulder must pass around the sleeve that is drawn.
    pub drawn_limbs: bool,
}

/// One garment of a sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct Garment {
    /// The first bone of its tree, or the mesh of its legs skirt, or "body"
    /// for particles that no garment bone carries.
    pub name: String,
    pub class: Class,
    pub values: Values,
}

/// What places a particle each substep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Moved by the solver.
    Free,
    /// On its skinned place, and kept out of the thighs (`out_of_thighs`).
    Pinned,
    /// A particle of a legs skirt that does not hang at all. It is placed
    /// on its skinned place and then pushed out of the body.
    Held,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Free => "free",
            Role::Pinned => "pinned",
            Role::Held => "held",
        }
    }
}

/// A tree of garment bones as `Pattern::new` reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Worn {
    pub name: String,
    pub class: Class,
    pub bones: Vec<usize>,
}

/// One row of the body's part list in the print.
pub(crate) struct PartRow {
    pub(crate) name: &'static str,
    pub(crate) radius: f32,
    pub(crate) fitted: [f32; 2],
    pub(crate) drawn: f32,
    /// The least and the most radius of the part's shape.
    pub(crate) shape: Option<[f32; 2]>,
    pub(crate) cape_only: bool,
}

/// The print of a pattern's garments and body (`Pattern::profile`).
pub(crate) fn print(
    garments: &[(&Garment, [usize; 3])],
    sheets: &[(String, [usize; 3])],
    parts: &[PartRow],
) -> String {
    let mut out = String::new();
    let yes = |b: bool| if b { "yes" } else { "no" };
    let _ = writeln!(out, "garments");
    for (garment, [free, pinned, held]) in garments {
        let v = &garment.values;
        let _ = writeln!(
            out,
            "  {:<24} {:<10}  free {free:>4}  pinned {pinned:>4}  held {held:>4}",
            garment.name,
            garment.class.name(),
        );
        let _ = writeln!(
            out,
            "    lift {:.2}  self collision {}  edges apart {}  untangle pull {}  fold damping {:.2}  floor follows skin {}  one-sided body {}  drawn limbs {}",
            v.lift,
            yes(v.self_collision),
            yes(v.edge_separation),
            yes(v.untangle_pull),
            v.fold_damping,
            yes(v.floor_follows_skin),
            yes(v.one_sided_body),
            yes(v.drawn_limbs),
        );
    }
    let _ = writeln!(out, "sheets (drawn vertices)");
    for (name, [particles, followers, skinned]) in sheets {
        let _ = writeln!(
            out,
            "  {name:<24} particles {particles:>4}  followers {followers:>4}  by skin {skinned:>4}"
        );
    }
    let _ = writeln!(
        out,
        "body (radii in cm: ragdoll, fitted at each end, drawn, shape least to most)"
    );
    for part in parts {
        let shape = part.shape.map_or(String::from("-"), |[least, most]| {
            format!("{:.1} to {:.1}", least * 100.0, most * 100.0)
        });
        let _ = writeln!(
            out,
            "  {:<12} {:>5.1}  {:>5.1} {:>5.1}  {:>5.1}  {shape}{}",
            part.name,
            part.radius * 100.0,
            part.fitted[0] * 100.0,
            part.fitted[1] * 100.0,
            part.drawn * 100.0,
            if part.cape_only { "  (capes only)" } else { "" },
        );
    }
    out
}
