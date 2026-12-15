//! A saved map's explored cells into kjk's grid (`sim::fog`). kjk's grid
//! is not changed. For each of its cells, the import finds the game's cell
//! at the same place in the area and copies that cell's bit.

use fmt_odyssey::save::AreaMap;
use sim::fog::Explored;

use crate::install::ModuleFacts;
use crate::report::{Fact, Report};

/// The game's widest map, and the width a `MapResX` of 0 stands for.
pub const WIDEST: i32 = 88;

/// The map's width the game computes from an area's `MapResX`.
pub fn width_of(res_x: i32) -> i32 {
    if res_x <= 0 {
        WIDEST
    } else {
        res_x.min(WIDEST)
    }
}

/// Module `module`'s explored cells in kjk's grid, from `saved`; none when
/// the install's area has no map, when the widths differ (reported) or
/// when no cell is explored.
pub(crate) fn explored(
    module: &str,
    saved: &AreaMap,
    facts: &ModuleFacts,
    report: &mut Report,
) -> Option<Explored> {
    let (res_x, cells) = (facts.map_res_x?, facts.cells?);
    let width = width_of(res_x);
    if i64::from(saved.width) != i64::from(width) {
        report.push(Fact::MapWidth {
            module: module.to_string(),
            saved: i32::try_from(saved.width).unwrap_or(i32::MAX),
            install: width,
        });
        return None;
    }
    let [columns, rows] = cells.map(f64::from);
    // The game's cell under the middle of kjk's cell: the same fraction
    // across the map's `w` columns and down its `h` rows.
    let game_cell = |cell: usize, count: f64, size: u32| {
        ((cell as f64 + 0.5) / count * f64::from(size)).floor() as u64
    };
    let grid = Explored::from_cells(module, cells, |column, row| {
        saved.explored(
            game_cell(column, columns, saved.width),
            game_cell(row, rows, saved.height),
        )
    });
    let [columns, rows] = cells.map(usize::from);
    let any = (0..rows).any(|row| (0..columns).any(|column| grid.explored(column, row)));
    any.then_some(grid)
}
