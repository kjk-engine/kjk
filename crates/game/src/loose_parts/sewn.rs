//! The cloth of a body as `drape` draws it. A robe of the games is a sheet
//! that the solver moves itself (`loose::Cloth`). The loose cloth of a remade
//! outfit is a fine mesh that follows a simple guide (`loose::drape`). The
//! smaller models of a remade body show the same cloth.

use bevy::math::Affine3;
use bevy::prelude::*;
use loose::Cloth;
use loose::drape::Drape;
use loose_wear::Wearing;
use loose_wear::dressed::Garments;
use loose_wear::model::{Model, Skirt};

/// A mesh with points that cloth moves.
#[derive(Clone, Copy)]
pub(super) struct Sheet<'a> {
    /// The node of the body that has the mesh.
    pub(super) node: usize,
    /// How many points the mesh has.
    pub(super) count: usize,
    /// The points that the cloth moves. The number of a point that the mesh
    /// does not have any more is `u32::MAX`.
    pub(super) points: &'a [u32],
}

/// The meshes of `model` with points that cloth moves.
pub(super) fn sheets(model: &Model) -> impl Iterator<Item = Sheet<'_>> {
    let robe = (model.sheet().filter(|_| model.garments.is_none())).map(robe_sheets);
    let remade = model.garments.as_ref().map(garment_sheets);
    robe.into_iter()
        .flatten()
        .chain(remade.into_iter().flatten())
}

fn robe_sheets(skirt: &Skirt) -> impl Iterator<Item = Sheet<'_>> {
    (skirt.sheets.iter().enumerate()).map(|(sheet, &(node, count))| Sheet {
        node,
        count,
        points: skirt.pattern.drawn_of(sheet),
    })
}

fn garment_sheets(garments: &Garments) -> impl Iterator<Item = Sheet<'_>> {
    let full = garments.meshes.iter().map(|mesh| Sheet {
        node: mesh.node,
        count: mesh.count,
        // Clothes above it may hide a whole mesh.
        points: match mesh.mesh {
            usize::MAX => &[],
            _ => &mesh.points,
        },
    });
    full.chain(garments.smaller.iter().map(|mesh| Sheet {
        node: mesh.node,
        count: mesh.count,
        points: &mesh.points,
    }))
}

/// The cloth that the solver of a body moves.
#[derive(Clone, Copy)]
pub(super) enum Sewn<'a> {
    Robe(&'a Skirt, &'a Cloth),
    Remade(&'a Garments, &'a Drape),
}

impl<'a> Sewn<'a> {
    pub(super) fn of(model: &'a Model, wearing: &'a Wearing) -> Option<Self> {
        if let Some(garments) = &model.garments {
            return Some(Self::Remade(garments, wearing.drape()?));
        }
        Some(Self::Robe(model.sheet()?, wearing.cloth.as_ref()?))
    }

    /// A number that stays the same while the body wears the same cloth.
    pub(super) fn key(&self) -> usize {
        match self {
            Self::Robe(skirt, _) => std::sync::Arc::as_ptr(&skirt.pattern) as usize,
            Self::Remade(garments, _) => std::sync::Arc::as_ptr(&garments.pattern) as usize,
        }
    }

    pub(super) fn sheets(&self) -> Vec<Sheet<'a>> {
        match self {
            Self::Robe(skirt, _) => robe_sheets(skirt).collect(),
            Self::Remade(garments, _) => garment_sheets(garments).collect(),
        }
    }

    /// Whether the body can be drawn without some of the meshes. The smaller
    /// models of a remade body are in the scene only when the setting for the
    /// character detail allows them.
    pub(super) fn may_lack(&self) -> bool {
        matches!(self, Self::Remade(..))
    }

    /// Adds the places and the normals of the points of the sheet `sheet` to
    /// `out`, as `parent` moves them, in the order of `Sheet::points`.
    pub(super) fn places(&self, sheet: usize, parent: &Affine3, out: &mut Vec<(Vec3, Vec3)>) {
        let turn = parent.matrix3;
        let moved = |&(at, normal): &(Vec3, Vec3)| {
            (
                turn * at + parent.translation,
                (turn * normal).normalize_or_zero(),
            )
        };
        match self {
            Self::Robe(_, cloth) => out.extend(cloth.drawn_of(sheet).iter().map(moved)),
            Self::Remade(garments, drape) => match sheet.checked_sub(garments.meshes.len()) {
                None => out.extend(drape.drawn(sheet).iter().map(moved)),
                Some(smaller) => {
                    let Some(mesh) = garments.smaller.get(smaller) else {
                        return;
                    };
                    let of = |&[mesh, at]: &[u32; 2]| &drape.drawn(mesh as usize)[at as usize];
                    out.extend(mesh.from.iter().map(|from| moved(of(from))));
                }
            },
        }
    }
}
