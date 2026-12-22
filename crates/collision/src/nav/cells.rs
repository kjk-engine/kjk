//! Grids of cells seen from above: the faces of a navigation mesh by the
//! cells that their extent touches, and the edges of the mesh by the cells
//! near them.
//!
//! The cells are [`CELL`](super::CELL) metres square. A grid keeps its
//! lists flat: the cells in ascending order, each as one number
//! ([`key`]), where each cell's list starts, and the numbers of all the
//! lists one after the other. A look at a cell is a binary search.
//!
//! A face is kept in every cell that its extent in x and y touches. Most
//! walkmesh faces are a few metres across. A few areas have faces that are
//! kilometres across. The walkmesh of K1's turret area after Taris
//! (`m12ab`) is two faces 3.9 km across, which would touch 3.9 million
//! cells. So a face whose extent touches more than [`MOST`] cells is kept
//! in the grid's list of large faces instead, with the span of cells it
//! touches. A look at a cell meets the faces listed in the cell, and the
//! large faces whose span holds the cell, merged in ascending order. Those
//! are the same faces, in the same order, that one grid with every face in
//! its cells would return.
//!
//! An edge is kept only in the cells near the line it runs along
//! ([`near_segment`]), not in every cell of its box, so a long diagonal
//! edge touches a few cells for each cell of its length. An edge so long
//! that it would touch more than [`LONG`] cells goes to the large list.

use super::{CELL, Vec3, cell};
use crate::vector::DetFloat as _;

/// A cell: its column and row.
pub(super) type Cell = (i32, i32);

/// The most cells that a face's extent may touch and still be listed by
/// cell: a box of 64 m by 64 m. In the 199 areas of K1 and TSL, 173
/// walkmesh faces in 14 areas are larger, at most 50 in one area (TSL's
/// `211tel`). A look at a cell checks every large face, so the limit is
/// kept high enough that few faces are large. With a limit of 256 cells,
/// TSL's `371nar` had 147 large faces, and a look took a fifth longer
/// than with the grid before this one.
const MOST: u64 = 1024;
/// The most columns and rows together that an edge's box may span and
/// still be listed by cell: an edge about 130 km long. No walkmesh has one.
const LONG: u64 = 1 << 16;

/// A cell as one number that sorts as the cells do: by column, then by
/// row.
fn key((x, y): Cell) -> u64 {
    let unsigned = |v: i32| u64::from(v.cast_unsigned() ^ 0x8000_0000);
    (unsigned(x) << 32) | unsigned(y)
}

/// The cell of a [`key`].
fn cell_of(key: u64) -> Cell {
    let signed = |v: u64| (v as u32 ^ 0x8000_0000).cast_signed();
    (signed(key >> 32), signed(key))
}

/// The cells of a box, from its lowest to its highest corner (both kept).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub low: Cell,
    pub high: Cell,
}

impl Span {
    /// The cells round a face's corners.
    pub fn of(corners: &[Vec3; 3]) -> Span {
        let xs = corners.map(|p| p[0]);
        let ys = corners.map(|p| p[1]);
        Span {
            low: cell(xs[0].fmin(xs[1]).fmin(xs[2]), ys[0].fmin(ys[1]).fmin(ys[2])),
            high: cell(xs[0].fmax(xs[1]).fmax(xs[2]), ys[0].fmax(ys[1]).fmax(ys[2])),
        }
    }

    /// The cells of the box round `a` and `b`, widened by `reach` metres.
    pub fn round(a: Vec3, b: Vec3, reach: f32) -> Span {
        Span {
            low: cell(a[0].fmin(b[0]) - reach, a[1].fmin(b[1]) - reach),
            high: cell(a[0].fmax(b[0]) + reach, a[1].fmax(b[1]) + reach),
        }
    }

    pub fn holds(&self, at: Cell) -> bool {
        self.meets(&Span { low: at, high: at })
    }

    /// Whether the two boxes share a cell.
    pub fn meets(&self, other: &Span) -> bool {
        self.low.0 <= other.high.0
            && other.low.0 <= self.high.0
            && self.low.1 <= other.high.1
            && other.low.1 <= self.high.1
    }

    /// Its columns and its rows. Each is at most 2^32, so neither
    /// overflows, and a turned-round box has none.
    fn sides(&self) -> (u64, u64) {
        let side = |low: i32, high: i32| (i64::from(high) - i64::from(low) + 1).max(0) as u64;
        (side(self.low.0, self.high.0), side(self.low.1, self.high.1))
    }

    /// How many cells it holds, at most `u64::MAX`.
    fn cells(&self) -> u64 {
        let (columns, rows) = self.sides();
        columns.saturating_mul(rows)
    }
}

/// See the module documentation.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Grid {
    /// The cells that have a list, each as its [`key`], in ascending
    /// order.
    cells: Vec<u64>,
    /// Where each cell's list starts in `listed`.
    starts: Vec<u32>,
    /// The lists of the cells one after the other, each ascending.
    listed: Vec<u32>,
    /// The large ones, ascending, with the span of cells that each touches.
    large: Vec<(u32, Span)>,
}

impl Grid {
    /// The grid of `listed` (a cell and a number in it, each pair once)
    /// and `large` (in ascending order).
    fn new(mut listed: Vec<(Cell, u32)>, large: Vec<(u32, Span)>) -> Grid {
        // Sorted as pairs, which take less room than a key with a number.
        listed.sort_unstable();
        let mut grid = Grid {
            large,
            ..Grid::default()
        };
        for (at, number) in listed {
            let at = key(at);
            if grid.cells.last() != Some(&at) {
                grid.cells.push(at);
                grid.starts.push(grid.listed.len() as u32);
            }
            grid.listed.push(number);
        }
        grid
    }

    /// The grid of faces whose spans are `spans`, face `i` the `i`th.
    pub fn of_faces(spans: impl IntoIterator<Item = Span>) -> Grid {
        let (mut listed, mut large) = (Vec::new(), Vec::new());
        for (face, span) in (0u32..).zip(spans) {
            if span.cells() > MOST {
                large.push((face, span));
                continue;
            }
            for x in span.low.0..=span.high.0 {
                listed.extend((span.low.1..=span.high.1).map(|y| ((x, y), face)));
            }
        }
        Grid::new(listed, large)
    }

    /// The grid of segments, segment `i` the `i`th, each in the cells
    /// within `reach` metres of it ([`near_segment`]). A segment too long
    /// to list goes to the large list with the box round it widened by
    /// `reach`.
    pub fn of_segments(segments: impl IntoIterator<Item = (Vec3, Vec3)>, reach: f32) -> Grid {
        let (mut listed, mut large) = (Vec::new(), Vec::new());
        for (at, (a, b)) in (0u32..).zip(segments) {
            let span = Span::round(a, b, reach);
            let (columns, rows) = span.sides();
            if columns.saturating_add(rows) > LONG {
                large.push((at, span));
                continue;
            }
            listed.extend(near_segment(a, b, reach).map(|cell| (cell, at)));
        }
        Grid::new(listed, large)
    }

    fn list(&self, index: usize) -> &[u32] {
        let start = self.starts[index] as usize;
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.listed.len(), |&end| end as usize);
        &self.listed[start..end]
    }

    /// The numbers in the cell `at`, the large ones included, in
    /// ascending order.
    pub fn at(&self, at: Cell) -> Merged<'_> {
        let listed = match self.cells.binary_search(&key(at)) {
            Ok(index) => self.list(index),
            Err(_) => &[],
        };
        Merged {
            at,
            listed,
            large: &self.large,
        }
    }

    /// The numbers in any cell of `span`, the large ones included, in no
    /// set order and some more than once.
    pub fn in_span(&self, span: Span) -> impl Iterator<Item = u32> + '_ {
        // Only the columns that have cells, however wide the span.
        let (first, last) = match (self.cells.first(), self.cells.last()) {
            (Some(&first), Some(&last)) => (
                span.low.0.max(cell_of(first).0),
                span.high.0.min(cell_of(last).0),
            ),
            _ => (1, 0),
        };
        let listed = (first..=last).flat_map(move |x| {
            let (low, high) = (key((x, span.low.1)), key((x, span.high.1)));
            let from = self.cells.partition_point(|&at| at < low);
            let to = self.cells.partition_point(|&at| at <= high);
            (from..to).flat_map(|index| self.list(index).iter().copied())
        });
        let large = (self.large.iter())
            .filter(move |(_, theirs)| theirs.meets(&span))
            .map(|&(number, _)| number);
        listed.chain(large)
    }

    /// Each cell's list, without the large ones.
    pub fn lists(&self) -> impl Iterator<Item = &[u32]> {
        (0..self.cells.len()).map(|index| self.list(index))
    }

    /// The large ones, with their spans.
    pub fn large(&self) -> &[(u32, Span)] {
        &self.large
    }

    /// About how many bytes it takes in memory.
    pub fn memory_bytes(&self) -> usize {
        use std::mem::size_of;
        self.cells.capacity() * size_of::<u64>()
            + (self.starts.capacity() + self.listed.capacity()) * size_of::<u32>()
            + self.large.capacity() * size_of::<(u32, Span)>()
    }

    /// For the store (`NavMesh::encode`).
    pub fn encode(&self, out: &mut crate::pack::Out) {
        out.len(self.cells.len());
        for (index, &at) in self.cells.iter().enumerate() {
            let (x, y) = cell_of(at);
            out.u32(x as u32);
            out.u32(y as u32);
            let list = self.list(index);
            out.len(list.len());
            for &number in list {
                out.u32(number);
            }
        }
        out.len(self.large.len());
        for &(number, span) in &self.large {
            out.u32(number);
            for value in [span.low.0, span.low.1, span.high.0, span.high.1] {
                out.u32(value as u32);
            }
        }
    }

    /// What `encode` wrote, for a mesh of `faces` faces. Refused when a
    /// cell comes before the one before it or is listed twice, a list is
    /// empty or not in ascending order, a number is `faces` or more, a span
    /// is turned round, or a face is both large and in a cell's list.
    pub fn decode(input: &mut crate::pack::In, faces: u32) -> Result<Grid, crate::pack::Bad> {
        let bad = |why| Err(crate::pack::Bad(why));
        let mut grid = Grid::default();
        for _ in 0..input.len(12)? {
            let at = key((input.i32()?, input.i32()?));
            if grid.cells.last().is_some_and(|&last| last >= at) {
                return bad("a grid's cells out of order");
            }
            grid.cells.push(at);
            grid.starts.push(grid.listed.len() as u32);
            let count = input.len(4)?;
            let start = grid.listed.len();
            for _ in 0..count {
                grid.listed.push(input.u32()?);
            }
            if count == 0 || !ascending(&grid.listed[start..], faces) {
                return bad("a grid cell's faces out of order");
            }
        }
        for _ in 0..input.len(20)? {
            let number = input.u32()?;
            let low = (input.i32()?, input.i32()?);
            let high = (input.i32()?, input.i32()?);
            let span = Span { low, high };
            if span.cells() == 0 {
                return bad("a grid span turned round");
            }
            grid.large.push((number, span));
        }
        let large: Vec<u32> = grid.large.iter().map(|&(number, _)| number).collect();
        if !ascending(&large, faces) {
            return bad("a grid's large faces out of order");
        }
        if grid
            .listed
            .iter()
            .any(|number| large.binary_search(number).is_ok())
        {
            return bad("a face both large and in a grid cell");
        }
        Ok(grid)
    }
}

/// Whether `list` names faces of a mesh of `faces` faces, each once, in
/// ascending order.
fn ascending(list: &[u32], faces: u32) -> bool {
    list.last().is_none_or(|&last| last < faces) && list.windows(2).all(|two| two[0] < two[1])
}

/// The numbers in one cell, in ascending order ([`Grid::at`]): those of
/// the cell's list, merged with the large ones whose span holds the cell.
pub(super) struct Merged<'a> {
    at: Cell,
    listed: &'a [u32],
    large: &'a [(u32, Span)],
}

impl Iterator for Merged<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        while let Some(((_, span), rest)) = self.large.split_first() {
            if span.holds(self.at) {
                break;
            }
            self.large = rest;
        }
        let from_large = match (self.listed.first(), self.large.first()) {
            (Some(&listed), Some(&(large, _))) => large < listed,
            (None, Some(_)) => true,
            (_, None) => false,
        };
        if from_large {
            let (&(number, _), rest) = self.large.split_first()?;
            self.large = rest;
            Some(number)
        } else {
            let (&number, rest) = self.listed.split_first()?;
            self.listed = rest;
            Some(number)
        }
    }
}

/// The cells that hold a point within `reach` metres of the segment
/// `a`–`b`, seen from above, among the cells of the box round the segment
/// widened by `reach` ([`Span::round`]). It may give a few cells more, for
/// rounding, never fewer. A long diagonal segment touches a few cells for
/// each column it crosses, not every cell of its box.
pub(super) fn near_segment(a: Vec3, b: Vec3, reach: f32) -> impl Iterator<Item = Cell> {
    let span = Span::round(a, b, reach);
    let [ax, ay, bx, by] = [a[0], a[1], b[0], b[1]].map(f64::from);
    // A centimetre and a few millionths of the coordinates' size more than
    // `reach`, for the rounding of the points that the callers measure.
    let size = [ax, ay, bx, by]
        .iter()
        .fold(0.0, |most: f64, v| most.fmax(v.abs()));
    let far = f64::from(reach) + 0.01 + 1e-6 * size;
    let width = f64::from(CELL);
    (span.low.0..=span.high.0).flat_map(move |x| {
        // The stretch of the segment within `far` of the column, and the
        // rows within `far` of that stretch.
        let (left, right) = (
            f64::from(x) * width - far,
            f64::from(x) * width + width + far,
        );
        let (from, to) = if ax == bx {
            (0.0, 1.0)
        } else {
            let (one, other) = ((left - ax) / (bx - ax), (right - ax) / (bx - ax));
            (one.fmin(other).fmax(0.0), one.fmax(other).fmin(1.0))
        };
        let (y_from, y_to) = (ay + (by - ay) * from, ay + (by - ay) * to);
        let row = |y: f64| (y / width).floor() as i32;
        let low = row(y_from.fmin(y_to) - far).max(span.low.1);
        let high = row(y_from.fmax(y_to) + far).min(span.high.1);
        // A column the segment misses has no rows.
        let (low, high) = if from <= to { (low, high) } else { (1, 0) };
        (low..=high).map(move |y| (x, y))
    })
}

/// Faces of every size, two of them kilometres wide, and one far past any
/// area: a look at each cell round them meets the faces one grid with
/// every face in its cells would, in the same order; the wide faces fill
/// no cell; the grid reads back from its bytes as it was; and bytes that
/// are not a grid are refused. A segment 5.5 km long across the grid is in
/// a few cells for each column, and each cell within its reach of it.
#[cfg(feature = "probes")]
pub(super) fn probe() -> Result<String, String> {
    let span = |low: Cell, high: Cell| Span { low, high };
    let spans = [
        span((0, 0), (2, 3)),
        // The turret area's walkmesh.
        span((-787, -980), (1182, 988)),
        span((1, 1), (1, 1)),
        // TSL's 421dxn.
        span((-1569, -1569), (1568, 1568)),
        span((-3, 2), (4, 2)),
        // A swoop track's face, 8 km along: wide one way only.
        span((0, -5), (4000, 5)),
        // Exactly as many cells as a listed face may touch, and one more
        // column.
        span((-32, -32), (-1, -1)),
        span((-33, -32), (-1, -1)),
        // Corners as far apart as cells go: its count must not overflow.
        span((i32::MIN, i32::MIN), (i32::MAX, i32::MAX)),
    ];
    let grid = Grid::of_faces(spans);
    let one_grid = |at: Cell| -> Vec<u32> {
        (0..spans.len() as u32)
            .filter(|&face| spans[face as usize].holds(at))
            .collect()
    };
    let mut looks = 0;
    let points = (-40..10)
        .flat_map(|x| (-40..10).map(move |y| (x, y)))
        .chain([
            (1182, 988),
            (1183, 0),
            (-1569, 1568),
            (-1570, 0),
            (4000, 5),
            (4001, 5),
            (i32::MIN, i32::MAX),
        ]);
    for at in points {
        looks += 1;
        let met: Vec<u32> = grid.at(at).collect();
        if met != one_grid(at) {
            return Err(format!(
                "at {at:?} met {met:?}, one grid has {:?}",
                one_grid(at)
            ));
        }
    }
    let large: Vec<u32> = grid.large.iter().map(|&(face, _)| face).collect();
    let bytes = |grid: &Grid| {
        let mut out = crate::pack::Out::default();
        grid.encode(&mut out);
        out.0
    };
    let stored = bytes(&grid);
    let read = Grid::decode(&mut crate::pack::In(&stored), spans.len() as u32);
    // Grids that are not valid, for a mesh of two faces: a cell after a
    // later one, a cell twice, a face past the mesh, a list out of order, a
    // span turned round, a face both large and listed.
    let bad = |cells: &[(Cell, &[u32])], large: &[(u32, Span)]| {
        let mut grid = Grid {
            large: large.to_vec(),
            ..Grid::default()
        };
        for &(at, list) in cells {
            grid.cells.push(key(at));
            grid.starts.push(grid.listed.len() as u32);
            grid.listed.extend(list);
        }
        bytes(&grid)
    };
    let refused = [
        bad(&[((1, 0), &[0]), ((0, 0), &[0])], &[]),
        bad(&[((0, 0), &[0]), ((0, 0), &[1])], &[]),
        bad(&[((0, 0), &[9])], &[]),
        bad(&[((0, 0), &[1, 0])], &[]),
        bad(&[], &[(0, span((5, 0), (0, 0)))]),
        bad(&[((0, 0), &[0])], &[(0, span((0, 0), (99, 99)))]),
    ]
    .iter()
    .filter(|bytes| Grid::decode(&mut crate::pack::In(bytes), 2).is_ok())
    .count();
    // A segment 5.5 km long from the south-west to the north-east of the
    // turret area, and the cells within 0.72 m of it: each point within
    // 0.72 m lies in one of them.
    let (a, b) = ([-1572.3, -1959.2, 0.0], [2364.7, 1977.8, 0.0]);
    let reach = 0.72;
    let near: std::collections::BTreeSet<Cell> = near_segment(a, b, reach).collect();
    let d = super::sub(b, a);
    let distance = |p: Vec3| {
        let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]))
            .clamp(0.0, 1.0);
        super::flat_length(p, super::lerp(a, b, t))
    };
    let missed = (0..4000)
        .map(|step| {
            let p = super::lerp(a, b, step as f32 / 4000.0);
            let side = (step % 9) as f32 / 8.0 - 0.5;
            [p[0] + side, p[1] - side, 0.0]
        })
        .filter(|&p| distance(p) <= reach && !near.contains(&cell(p[0], p[1])))
        .count();
    let detail = format!(
        "{} listed, {} large, {looks} looks, {} bytes, {refused} of 6 bad grids read; a 5.5 km segment in {} cells, {missed} points near it missed",
        grid.listed.len(),
        large.len(),
        stored.len(),
        near.len()
    );
    let same = read.as_ref() == Ok(&grid);
    if large != [1, 3, 5, 7, 8]
        || grid.listed.len() > 1100
        || !same
        || refused > 0
        || near.len() > 10_000
        || missed > 0
    {
        return Err(format!("{detail}; read back the same: {same}"));
    }
    Ok(detail)
}
