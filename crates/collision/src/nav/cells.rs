//! The faces of a navigation mesh by the grid cells that their extent
//! touches, seen from above.
//!
//! The grid's cells are [`CELL`](super::CELL) metres square. A look at a
//! point starts from the faces of the cell that the point lies in. A face
//! is kept in every cell that its extent in x and y touches, so the grid
//! has about one entry for every four square metres of a face's box. Most
//! walkmesh faces are a few metres across. A few areas have faces that are
//! kilometres across. The walkmesh of K1's turret area after Taris
//! (`m12ab`) is two faces 3.9 km across, and the walkmesh of TSL's
//! `421dxn` is two faces 6.3 km across. In one grid, those faces filled
//! 3.9 million and 9.8 million cells.
//!
//! So a face whose extent touches more than [`MOST`] cells is kept in a
//! coarser level instead. The cells of that level are [`SPREAD`] times as
//! wide. A face that still touches more than [`MOST`] of them goes to the
//! next coarser level, and so on. Each face in a coarse level keeps the
//! span of fine cells that it touches. A look at a fine cell meets the
//! faces of that cell, and the faces of the coarse cells over it whose
//! span covers the fine cell. Those are the same faces, in the same
//! ascending order, that one grid of fine cells with every face in it
//! would return. An area whose faces each touch at most [`MOST`] cells has no
//! coarse level, and its grid is exactly the one grid.

use std::collections::BTreeMap;

use super::{Vec3, cell};
use crate::vector::DetFloat as _;

/// A cell of the finest level: its column and row.
pub(super) type Cell = (i32, i32);

/// The most cells of its level that a face's extent may touch: a box of
/// 128 m by 128 m in the finest level. Every walkmesh face of K1 and TSL
/// is smaller, except some faces of the minigame areas and of two rooms of
/// TSL's `501ond`.
const MOST: i64 = 4096;
/// How many times wider each level's cells are than the level below.
const SPREAD: i64 = 32;
/// How many coarse levels there are. The cells of the coarsest level are
/// `SPREAD` to this power times [`CELL`](super::CELL) wide, which is far
/// more than any area spans.
const COARSE: usize = 6;

/// The fine cells a face's extent touches, from its lowest to its highest
/// corner (both kept).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub low: Cell,
    pub high: Cell,
}

impl Span {
    /// The fine cells round a face's corners.
    pub fn of(corners: &[Vec3; 3]) -> Span {
        let xs = corners.map(|p| p[0]);
        let ys = corners.map(|p| p[1]);
        Span {
            low: cell(xs[0].fmin(xs[1]).fmin(xs[2]), ys[0].fmin(ys[1]).fmin(ys[2])),
            high: cell(xs[0].fmax(xs[1]).fmax(xs[2]), ys[0].fmax(ys[1]).fmax(ys[2])),
        }
    }

    fn holds(&self, at: Cell) -> bool {
        (self.low.0..=self.high.0).contains(&at.0) && (self.low.1..=self.high.1).contains(&at.1)
    }

    /// The span in the cells of `level` (0 the finest), and how many cells
    /// of that level it touches.
    fn at_level(&self, level: usize) -> (Cell, Cell, i64) {
        let low = coarse(self.low, level);
        let high = coarse(self.high, level);
        let count =
            (i64::from(high.0) - i64::from(low.0) + 1) * (i64::from(high.1) - i64::from(low.1) + 1);
        (low, high, count)
    }
}

/// The cell of `level` (0 the finest) that the fine cell `at` lies in.
fn coarse(at: Cell, level: usize) -> Cell {
    let width = SPREAD.pow(level as u32);
    (
        i64::from(at.0).div_euclid(width) as i32,
        i64::from(at.1).div_euclid(width) as i32,
    )
}

/// See the module documentation.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct FaceCells {
    /// The faces kept in the finest level, by cell, each list ascending.
    fine: BTreeMap<Cell, Vec<u32>>,
    /// The coarse levels, the least coarse first: the faces kept in each,
    /// by its own cell, with their spans of fine cells, each list ascending.
    coarse: Vec<BTreeMap<Cell, Vec<(u32, Span)>>>,
}

impl FaceCells {
    /// The grid of faces whose spans are `spans`, face `i` the `i`th.
    pub fn new(spans: impl IntoIterator<Item = Span>) -> FaceCells {
        let mut cells = FaceCells::default();
        for (face, span) in spans.into_iter().enumerate() {
            cells.add(face as u32, span);
        }
        cells
    }

    fn add(&mut self, face: u32, span: Span) {
        let level = (0..=COARSE)
            .find(|&level| span.at_level(level).2 <= MOST)
            .unwrap_or(COARSE);
        let (low, high, _) = span.at_level(level);
        for x in low.0..=high.0 {
            for y in low.1..=high.1 {
                if level == 0 {
                    self.fine.entry((x, y)).or_default().push(face);
                } else {
                    if self.coarse.len() < level {
                        self.coarse.resize_with(level, BTreeMap::new);
                    }
                    self.coarse[level - 1]
                        .entry((x, y))
                        .or_default()
                        .push((face, span));
                }
            }
        }
    }

    /// The faces whose extent touches the fine cell `at`, in ascending
    /// order.
    pub fn at(&self, at: Cell) -> FacesAt<'_> {
        let mut coarse: [&[(u32, Span)]; COARSE] = [&[]; COARSE];
        for (level, cells) in self.coarse.iter().enumerate() {
            coarse[level] = cells
                .get(&self::coarse(at, level + 1))
                .map_or(&[], Vec::as_slice);
        }
        FacesAt {
            at,
            fine: self.fine.get(&at).map_or(&[], Vec::as_slice),
            coarse,
            levels: self.coarse.len(),
        }
    }

    /// About how many bytes it takes in memory.
    pub fn memory_bytes(&self) -> usize {
        let fine: usize = self
            .fine
            .values()
            .map(|list| list.capacity() * std::mem::size_of::<u32>() + 48)
            .sum();
        let coarse: usize = self
            .coarse
            .iter()
            .flat_map(BTreeMap::values)
            .map(|list| list.capacity() * std::mem::size_of::<(u32, Span)>() + 48)
            .sum();
        fine + coarse
    }

    /// For the store (`NavMesh::encode`).
    pub fn encode(&self, out: &mut crate::pack::Out) {
        out.len(self.fine.len());
        for ((x, y), faces) in &self.fine {
            out.u32(*x as u32);
            out.u32(*y as u32);
            out.len(faces.len());
            for face in faces {
                out.u32(*face);
            }
        }
        out.len(self.coarse.len());
        for level in &self.coarse {
            out.len(level.len());
            for ((x, y), faces) in level {
                out.u32(*x as u32);
                out.u32(*y as u32);
                out.len(faces.len());
                for (face, span) in faces {
                    out.u32(*face);
                    for value in [span.low.0, span.low.1, span.high.0, span.high.1] {
                        out.u32(value as u32);
                    }
                }
            }
        }
    }

    /// What `encode` wrote, for a mesh of `faces` faces: refused when a
    /// list names a face past the mesh or is not in ascending order, or a
    /// level is past the coarsest.
    pub fn decode(input: &mut crate::pack::In, faces: u32) -> Result<FaceCells, crate::pack::Bad> {
        let mut fine = BTreeMap::new();
        for _ in 0..input.len(12)? {
            let at = (input.i32()?, input.i32()?);
            let list: Vec<u32> = (0..input.len(4)?)
                .map(|_| input.u32())
                .collect::<Result<_, _>>()?;
            if !ascending(list.iter().copied(), faces) {
                return Err(crate::pack::Bad("a grid cell's faces out of order"));
            }
            fine.insert(at, list);
        }
        let levels = input.len(4)?;
        if levels > COARSE {
            return Err(crate::pack::Bad("a grid level past the coarsest"));
        }
        let mut coarse = Vec::with_capacity(levels);
        for _ in 0..levels {
            let mut level = BTreeMap::new();
            for _ in 0..input.len(12)? {
                let at = (input.i32()?, input.i32()?);
                let list: Vec<(u32, Span)> = (0..input.len(20)?)
                    .map(|_| {
                        let face = input.u32()?;
                        let low = (input.i32()?, input.i32()?);
                        let high = (input.i32()?, input.i32()?);
                        Ok((face, Span { low, high }))
                    })
                    .collect::<Result<_, crate::pack::Bad>>()?;
                if !ascending(list.iter().map(|(face, _)| *face), faces) {
                    return Err(crate::pack::Bad("a grid cell's faces out of order"));
                }
                level.insert(at, list);
            }
            coarse.push(level);
        }
        Ok(FaceCells { fine, coarse })
    }
}

/// Whether `list` names faces of a mesh of `faces` faces, each once, in
/// ascending order.
fn ascending(list: impl IntoIterator<Item = u32>, faces: u32) -> bool {
    let mut last = None;
    list.into_iter().all(|face| {
        let fits = face < faces && last.is_none_or(|last| face > last);
        last = Some(face);
        fits
    })
}

/// The faces whose extent touches one fine cell, in ascending order
/// ([`FaceCells::at`]): those of the cell, merged with those of the coarse
/// cells over it whose span covers the cell.
pub(super) struct FacesAt<'a> {
    at: Cell,
    fine: &'a [u32],
    coarse: [&'a [(u32, Span)]; COARSE],
    /// How many coarse levels the grid has.
    levels: usize,
}

impl Iterator for FacesAt<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.levels == 0 {
            let (&face, rest) = self.fine.split_first()?;
            self.fine = rest;
            return Some(face);
        }
        // The first face of each level that touches the cell; the lowest of
        // them is next.
        let mut next = self.fine.first().map(|&face| (face, None));
        for level in 0..self.levels {
            while let Some(((face, span), rest)) = self.coarse[level].split_first() {
                if span.holds(self.at) {
                    if next.is_none_or(|(lowest, _)| *face < lowest) {
                        next = Some((*face, Some(level)));
                    }
                    break;
                }
                self.coarse[level] = rest;
            }
        }
        let (face, level) = next?;
        match level {
            None => self.fine = &self.fine[1..],
            Some(level) => self.coarse[level] = &self.coarse[level][1..],
        }
        Some(face)
    }
}

/// Faces of every size, two of them kilometres wide, kept in the levels:
/// a look at each cell round them meets the faces one grid of fine cells
/// would have, in the same order; the wide faces fill no fine cell; and
/// the grid reads back from its bytes as it was.
#[cfg(feature = "probes")]
pub(super) fn probe() -> Result<String, String> {
    let span = |low: Cell, high: Cell| Span { low, high };
    let spans = [
        span((0, 0), (2, 3)),
        // The turret area's walkmesh: a coarse level's.
        span((-787, -980), (1182, 988)),
        span((1, 1), (1, 1)),
        // TSL's 421dxn: a coarser level's.
        span((-1569, -1569), (1568, 1568)),
        span((-3, 2), (4, 2)),
        // A swoop track's face, 8 km along: wide one way only.
        span((0, -5), (4000, 5)),
    ];
    let cells = FaceCells::new(spans);
    let one_grid = |at: Cell| -> Vec<u32> {
        (0..spans.len() as u32)
            .filter(|&face| spans[face as usize].holds(at))
            .collect()
    };
    let fine: usize = cells.fine.values().map(Vec::len).sum();
    let mut looks = 0;
    let points = (-8..10).flat_map(|x| (-8..10).map(move |y| (x, y))).chain([
        (1182, 988),
        (1183, 0),
        (-1569, 1568),
        (-1570, 0),
        (4000, 5),
        (4001, 5),
    ]);
    for at in points {
        looks += 1;
        let met: Vec<u32> = cells.at(at).collect();
        if met != one_grid(at) {
            return Err(format!(
                "at {at:?} met {met:?}, one grid has {:?}",
                one_grid(at)
            ));
        }
    }
    let mut out = crate::pack::Out::default();
    cells.encode(&mut out);
    let read = FaceCells::decode(&mut crate::pack::In(&out.0), spans.len() as u32);
    let detail = format!(
        "{} coarse levels, {fine} fine entries, {looks} looks, {} bytes",
        cells.coarse.len(),
        out.0.len()
    );
    if cells.coarse.len() < 2 || fine > 1000 || read.as_ref() != Ok(&cells) {
        return Err(format!(
            "{detail}; read back the same: {}",
            read.as_ref() == Ok(&cells)
        ));
    }
    Ok(detail)
}
