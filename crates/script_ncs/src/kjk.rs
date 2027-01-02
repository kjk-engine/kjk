//! The routines that kjk adds to NWScript for vehicles and for ships in space.
//!
//! A script gets them with `#include "kjk_vehicles"`. The include is not a file of a game or of a
//! mod. It is part of the compiler, and its text declares routines as a game's `nwscript.nss`
//! does. Their numbers begin at [`FIRST`], far above the routines of both games, so one compiled
//! script means the same with either game.
//!
//! A compiled script holds the numbers. Therefore a routine never changes its place, its
//! parameters or its result. A new one comes at the end of the list.

use std::sync::LazyLock;

use crate::catalog::{Catalog, Routine};

/// The name of the include.
pub const INCLUDE: &str = "kjk_vehicles";

/// The text of the include.
pub const SOURCE: &str = include_str!("kjk_vehicles.nss");

/// The number of the first routine.
pub const FIRST: u16 = 0xE000;

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let mut catalog = Catalog::parse(SOURCE).expect("kjk_vehicles.nss is part of kjk");
    for routine in &mut catalog.routines {
        routine.id += FIRST;
    }
    catalog
});

/// The routines and the constants of the include. The place of a routine in the list is its
/// number without [`FIRST`].
pub fn catalog() -> &'static Catalog {
    &CATALOG
}

/// The place in the list of [`catalog`] of the routine with the number `id`. `None` for the
/// number of a game's routine.
pub fn place(id: u16) -> Option<usize> {
    id.checked_sub(FIRST).map(usize::from)
}

/// The routine of kjk with the number `id`.
pub fn routine(id: u16) -> Option<&'static Routine> {
    CATALOG.routines.get(place(id)?)
}
