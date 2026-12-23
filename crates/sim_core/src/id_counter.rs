//! The numbers of entities, items and lasting effects.
//!
//! A world counts through its own [`IdCounter`]s. A world alone counts to the
//! end of the range. In a universe of several cells the campaign leases blocks
//! of numbers to each cell ([`CampaignIdAllocator`]), so that two cells never
//! give out the same number, whichever of them steps first.

use crate::id_space;
use crate::wire::{ByteReader, DecodeError, Writer};

/// How many numbers of one kind a cell leases at once.
pub const ID_BLOCK: u32 = 4_096;

/// How many deferred orders (`DelayCommand`) each cell has for itself.
const ORDER_RANGE: u64 = 1 << 40;

/// How many runs of numbers a counter has at most.
const SPANS: usize = 3;

/// What a counter numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum IdKind {
    Entity = 0,
    /// Items count from 0. `id_space::FIRST_ITEM` is added to the number.
    Item = 1,
    /// Lasting effects.
    Effect = 2,
}

impl IdKind {
    pub const ALL: [Self; 3] = [Self::Entity, Self::Item, Self::Effect];

    const fn of(raw: u8) -> Self {
        match raw {
            0 => Self::Entity,
            1 => Self::Item,
            2 => Self::Effect,
            _ => panic!("no such kind of id"),
        }
    }

    /// One past the last number. The two highest effect ids stand for poison
    /// and for no effect.
    pub const fn limit(self) -> u32 {
        match self {
            Self::Entity => id_space::ENTITY_ID_LIMIT,
            Self::Item => id_space::ITEM_ID_MAX - id_space::FIRST_ITEM + 1,
            Self::Effect => u32::MAX - 1,
        }
    }

    /// How many whole blocks a cell has in reserve at the start of a tick. A
    /// tick makes more entities than anything else, because of its shots.
    pub const fn spares(self) -> u32 {
        match self {
            Self::Entity => 2,
            Self::Item | Self::Effect => 1,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Entity => "entity",
            Self::Item => "item",
            Self::Effect => "effect",
        }
    }
}

/// Two places have the same number to give out, so two things could get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdsShared(pub IdKind);

impl std::fmt::Display for IdsShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "two runs of {} ids overlap", self.0.name())
    }
}

impl std::error::Error for IdsShared {}

/// The campaign has no whole block of this kind left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdsExhausted(pub IdKind);

impl std::fmt::Display for IdsExhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no block of {ID_BLOCK} {} ids is left in the campaign",
            self.0.name()
        )
    }
}

impl std::error::Error for IdsExhausted {}

/// Numbers in a row: `next` is the first one, `end` is one past the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IdSpan {
    pub next: u32,
    pub end: u32,
}

impl IdSpan {
    pub const fn left(self) -> u32 {
        self.end.saturating_sub(self.next)
    }

    /// Takes up to `count` numbers off the front.
    fn cut(&mut self, count: u32) -> Self {
        let cut = Self {
            next: self.next,
            end: self.next + count.min(self.left()),
        };
        self.next = cut.end;
        cut
    }

    fn encode(self, out: &mut Writer) {
        out.u32(self.next);
        out.u32(self.end);
    }

    fn decode(input: &mut ByteReader, kind: IdKind) -> Result<Self, DecodeError> {
        let at = input.at();
        let span = Self {
            next: input.u32()?,
            end: input.u32()?,
        };
        if span.next > span.end || span.end > kind.limit() {
            return Err(input.invalid("run of ids", at));
        }
        Ok(span)
    }
}

/// Gives out the numbers of one kind. Every number comes from here and is
/// given out once, so nothing may be numbered by adding to a number that was
/// only looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdCounter<const KIND: u8> {
    /// The runs in the order in which they are used up.
    spans: [IdSpan; SPANS],
    /// How many times there was no number left since the last lease.
    refused: u32,
}

pub type EntityIds = IdCounter<{ IdKind::Entity as u8 }>;
pub type ItemIds = IdCounter<{ IdKind::Item as u8 }>;
pub type EffectIds = IdCounter<{ IdKind::Effect as u8 }>;

impl<const KIND: u8> Default for IdCounter<KIND> {
    fn default() -> Self {
        Self::alone(0)
    }
}

impl<const KIND: u8> IdCounter<KIND> {
    const WHAT: IdKind = IdKind::of(KIND);

    /// A counter that has not leased anything yet.
    pub const EMPTY: Self = Self::of_span(IdSpan { next: 0, end: 0 });

    /// The counter of a world alone, which counts from `next` to the end of
    /// the range.
    pub const fn alone(next: u32) -> Self {
        Self::of_span(IdSpan {
            next,
            end: Self::WHAT.limit(),
        })
    }

    const fn of_span(span: IdSpan) -> Self {
        let mut spans = [IdSpan { next: 0, end: 0 }; SPANS];
        spans[0] = span;
        Self { spans, refused: 0 }
    }

    /// The number that [`Self::take`] gives out next. It is for saving and
    /// comparing, never for numbering something.
    pub fn peek(&self) -> u32 {
        (self.spans.iter().find(|span| span.left() > 0))
            .unwrap_or(&self.spans[0])
            .next
    }

    pub fn left(&self) -> u32 {
        (self.spans.iter()).fold(0, |sum, span| sum.saturating_add(span.left()))
    }

    /// Whether something could not be made since the last lease, because no
    /// number was left.
    pub const fn has_refused(&self) -> bool {
        self.refused > 0
    }

    /// The next number, or `None` when all are used up. Whoever asks takes the
    /// number before changing anything, and then makes nothing.
    pub fn take(&mut self) -> Option<u32> {
        self.take_many(1)
    }

    /// The first of `count` numbers in a row, or `None` when no run is that
    /// long.
    pub fn take_many(&mut self, count: u32) -> Option<u32> {
        if count == 0 {
            return Some(self.peek());
        }
        if let Some(span) = self.spans.iter_mut().find(|span| span.left() >= count) {
            return Some(span.cut(count).next);
        }
        if self.refused == 0 {
            eprintln!(
                "ids: this cell has no {} ids left, so it makes nothing more that needs one until \
                 it leases new ones",
                Self::WHAT.name()
            );
        }
        self.refused = self.refused.saturating_add(1);
        None
    }

    /// Moves the used up runs to the back.
    fn close_ranks(&mut self) {
        self.spans.sort_by_key(|span| span.left() == 0);
    }

    /// Adds a run of new numbers. When there is no room for it, the shortest
    /// run comes back out.
    fn add(&mut self, new: IdSpan) -> Option<IdSpan> {
        self.refused = 0;
        self.close_ranks();
        let used = (self.spans.iter()).filter(|span| span.left() > 0).count();
        if let Some(last) = used.checked_sub(1).map(|last| &mut self.spans[last])
            && last.end == new.next
        {
            last.end = new.end;
            return None;
        }
        if let Some(free) = self.spans.get_mut(used) {
            *free = new;
            return None;
        }
        let shortest = (0..SPANS).min_by_key(|&at| self.spans[at].left())?;
        let out = std::mem::take(&mut self.spans[shortest]);
        self.close_ranks();
        self.spans[SPANS - 1] = new;
        Some(out)
    }

    pub fn encode(&self, out: &mut Writer) {
        for span in self.spans {
            span.encode(out);
        }
        out.u32(self.refused);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Self, DecodeError> {
        let mut spans = [IdSpan::default(); SPANS];
        for span in &mut spans {
            *span = IdSpan::decode(input, Self::WHAT)?;
        }
        Ok(Self {
            spans,
            refused: input.u32()?,
        })
    }
}

/// The counters of one cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellIds {
    pub entity: EntityIds,
    pub item: ItemIds,
    pub effect: EffectIds,
}

impl CellIds {
    /// The counters of a cell that has not leased anything yet.
    pub const EMPTY: Self = Self {
        entity: EntityIds::EMPTY,
        item: ItemIds::EMPTY,
        effect: EffectIds::EMPTY,
    };

    /// The runs of each kind, in the order of [`IdKind::ALL`].
    const fn runs(&self) -> [[IdSpan; SPANS]; IdKind::ALL.len()] {
        [self.entity.spans, self.item.spans, self.effect.spans]
    }

    /// Whether something could not be made since the last lease, because no
    /// number of its kind was left.
    pub const fn has_refused(&self) -> bool {
        self.entity.has_refused() || self.item.has_refused() || self.effect.has_refused()
    }

    pub fn encode(&self, out: &mut Writer) {
        self.entity.encode(out);
        self.item.encode(out);
        self.effect.encode(out);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Self, DecodeError> {
        Ok(Self {
            entity: EntityIds::decode(input)?,
            item: ItemIds::decode(input)?,
            effect: EffectIds::decode(input)?,
        })
    }
}

/// The permanent number of a ship, a part, an item or a person. It stays the
/// same when the thing moves to another cell, another process or another save,
/// and it is never given out twice. A `SimId` names an entity only inside one
/// running universe.
///
/// The numbers start at 1. Zero is for a thing that has no permanent number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct UniverseId(pub u64);

impl UniverseId {
    /// The thing has no permanent number.
    pub const NONE: Self = Self(0);

    pub const fn is_some(self) -> bool {
        self.0 != 0
    }
}

/// The numbers of one kind that no cell has.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Unleased {
    /// No cell has had a number from here on.
    top: u32,
    /// The runs below `top` that cells gave back, in order. No run touches the
    /// next one or `top`.
    free: Vec<IdSpan>,
}

impl Unleased {
    /// Up to `count` numbers from the run `at` in `free`.
    fn cut(&mut self, at: usize, count: u32) -> IdSpan {
        let cut = self.free[at].cut(count);
        self.free.retain(|span| span.left() > 0);
        cut
    }

    fn block(&mut self, kind: IdKind) -> Option<IdSpan> {
        if let Some(at) = (self.free.iter()).position(|span| span.left() >= ID_BLOCK) {
            return Some(self.cut(at, ID_BLOCK));
        }
        let end = (self.top.checked_add(ID_BLOCK)).filter(|&end| end <= kind.limit())?;
        Some(IdSpan {
            next: std::mem::replace(&mut self.top, end),
            end,
        })
    }

    fn give_back(&mut self, span: IdSpan) {
        if span.left() == 0 {
            return;
        }
        let at = self.free.partition_point(|free| free.next < span.next);
        self.free.insert(at, span);
        self.free.dedup_by(|next, before| {
            let touching = before.end == next.next;
            if touching {
                before.end = next.end;
            }
            touching
        });
        if let Some(last) = self.free.pop_if(|last| last.end == self.top) {
            self.top = last.next;
        }
    }

    /// [`CampaignIdAllocator::open`] for one counter.
    fn open<const KIND: u8>(&mut self) -> IdCounter<KIND> {
        let limit = IdKind::of(KIND).limit();
        let rest = IdSpan {
            next: std::mem::replace(&mut self.top, limit),
            end: limit,
        };
        if self.free.is_empty() {
            return IdCounter::of_span(rest);
        }
        let mut counter = IdCounter::of_span(self.cut(0, ID_BLOCK));
        counter.spans[1] = rest;
        counter
    }

    /// [`CampaignIdAllocator::settle`] for one counter.
    fn settle<const KIND: u8>(
        &mut self,
        counter: &mut IdCounter<KIND>,
    ) -> Result<(), IdsExhausted> {
        let limit = IdKind::of(KIND).limit();
        if let Some(rest) = counter.spans.iter_mut().find(|span| span.end == limit) {
            let block_end = rest.next.checked_next_multiple_of(ID_BLOCK);
            rest.end = block_end.map_or(limit, |end| end.min(limit));
            self.top = rest.end;
        }
        self.refill(counter)
    }

    /// [`CampaignIdAllocator::refill`] for one counter.
    fn refill<const KIND: u8>(
        &mut self,
        counter: &mut IdCounter<KIND>,
    ) -> Result<(), IdsExhausted> {
        let kind = IdKind::of(KIND);
        while counter.left() <= kind.spares() * ID_BLOCK {
            let block = self.block(kind).ok_or(IdsExhausted(kind))?;
            if let Some(out) = counter.add(block) {
                self.give_back(out);
            }
        }
        Ok(())
    }
}

/// Leases numbers to the cells of a universe, and has the campaign's counter
/// of permanent numbers ([`UniverseId`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignIdAllocator {
    kinds: [Unleased; IdKind::ALL.len()],
    next_order: u64,
    next_thing: u64,
}

impl Default for CampaignIdAllocator {
    /// Nothing is left to lease, because a world alone has every number. The
    /// first permanent number is 1.
    fn default() -> Self {
        Self {
            kinds: IdKind::ALL.map(|kind| Unleased {
                top: kind.limit(),
                free: Vec::new(),
            }),
            next_order: 0,
            next_thing: 1,
        }
    }
}

impl CampaignIdAllocator {
    /// A world alone becomes the first of several cells. Its counters `ids`
    /// keep one block and their reserve, and the rest can be leased to other
    /// cells. Its deferred orders have come to `next_order`.
    pub fn begin_sharing(
        &mut self,
        ids: &mut CellIds,
        next_order: u64,
    ) -> Result<(), IdsExhausted> {
        self.next_order = self.next_order.max(next_order.saturating_add(ORDER_RANGE));
        self.settle(ids)
    }

    /// One cell becomes a world alone. Its counters go on after every number
    /// that a cell has leased, and nothing is left to lease to other cells.
    pub fn end_sharing(&mut self) -> CellIds {
        let alone = CellIds {
            entity: EntityIds::alone(self.leased_end(IdKind::Entity)),
            item: ItemIds::alone(self.leased_end(IdKind::Item)),
            effect: EffectIds::alone(self.leased_end(IdKind::Effect)),
        };
        self.kinds = Self::default().kinds;
        alone
    }

    /// One past the highest number of `kind` that a cell has leased.
    pub fn leased_end(&self, kind: IdKind) -> u32 {
        self.kinds[kind as usize].top
    }

    /// The runs of `kind` that cells gave back.
    pub fn given_back(&self, kind: IdKind) -> &[IdSpan] {
        &self.kinds[kind as usize].free
    }

    /// The counters of a cell that starts. They have everything that was never
    /// leased, so that a module of any size gets its numbers in one piece. A
    /// run that another cell gave back is used up first. [`Self::settle`] ends
    /// the start.
    pub fn open(&mut self) -> CellIds {
        let [entity, item, effect] = &mut self.kinds;
        CellIds {
            entity: entity.open(),
            item: item.open(),
            effect: effect.open(),
        }
    }

    /// Takes back what a start left over ([`Self::open`]), down to the next
    /// multiple of a block, and leases the cell its reserve.
    pub fn settle(&mut self, ids: &mut CellIds) -> Result<(), IdsExhausted> {
        let [entity, item, effect] = &mut self.kinds;
        let entities = entity.settle(&mut ids.entity);
        let items = item.settle(&mut ids.item);
        let effects = effect.settle(&mut ids.effect);
        entities.and(items).and(effects)
    }

    /// Leases blocks until each counter has more in reserve than its spares
    /// ([`IdKind::spares`]). A counter keeps what it has when no block of its
    /// kind is left.
    pub fn refill(&mut self, ids: &mut CellIds) -> Result<(), IdsExhausted> {
        let [entity, item, effect] = &mut self.kinds;
        let entities = entity.refill(&mut ids.entity);
        let items = item.refill(&mut ids.item);
        let effects = effect.refill(&mut ids.effect);
        entities.and(items).and(effects)
    }

    /// Whether every number that is left is in one place only: in one run of
    /// one of the `cells`, or among those that can be leased.
    pub fn check_apart<'a>(
        &self,
        cells: impl IntoIterator<Item = &'a CellIds>,
    ) -> Result<(), IdsShared> {
        let mut all = self.kinds.clone().map(|unleased| {
            let rest = IdSpan {
                next: unleased.top,
                end: u32::MAX,
            };
            let mut runs = unleased.free;
            runs.push(rest);
            runs
        });
        for ids in cells {
            for (all, runs) in all.iter_mut().zip(ids.runs()) {
                all.extend(runs.into_iter().filter(|run| run.left() > 0));
            }
        }
        for (kind, runs) in IdKind::ALL.into_iter().zip(&mut all) {
            runs.sort_unstable_by_key(|run| run.next);
            if !runs.is_sorted_by(|before, after| before.end <= after.next) {
                return Err(IdsShared(kind));
            }
        }
        Ok(())
    }

    /// Takes back every number that a cell never gave out, because the cell is
    /// gone for good.
    pub fn give_back(&mut self, ids: &CellIds) {
        for (unleased, runs) in self.kinds.iter_mut().zip(ids.runs()) {
            for run in runs {
                unleased.give_back(run);
            }
        }
    }

    /// Where the deferred orders of a cell that starts begin. Each cell has a
    /// range of its own, so no two cells give out the same order.
    pub fn open_orders(&mut self) -> Option<u64> {
        let first = self.next_order;
        self.next_order = first.checked_add(ORDER_RANGE)?;
        Some(first)
    }

    /// A new permanent number. There is none when all of them are used up.
    pub fn name_thing(&mut self) -> Option<UniverseId> {
        let number = self.next_thing;
        self.next_thing = number.checked_add(1)?;
        Some(UniverseId(number))
    }

    pub fn encode(&self, out: &mut Writer) {
        for unleased in &self.kinds {
            out.u32(unleased.top);
            out.u32(unleased.free.len() as u32);
            for span in &unleased.free {
                span.encode(out);
            }
        }
        out.u64(self.next_order);
        out.u64(self.next_thing);
    }

    pub fn decode(input: &mut ByteReader) -> Result<Self, DecodeError> {
        let mut read = Self::default();
        for (kind, unleased) in IdKind::ALL.into_iter().zip(&mut read.kinds) {
            let at = input.at();
            unleased.top = input.u32()?;
            for _ in 0..input.u32()? {
                let span = IdSpan::decode(input, kind)?;
                let after = unleased.free.last().is_none_or(|last| last.end < span.next);
                if span.left() == 0 || !after {
                    return Err(input.invalid("order of the ids given back", at));
                }
                unleased.free.push(span);
            }
            let below = (unleased.free.last()).is_none_or(|last| last.end < unleased.top);
            if unleased.top > kind.limit() || !below {
                return Err(input.invalid("end of the leased ids", at));
            }
        }
        read.next_order = input.u64()?;
        read.next_thing = input.u64()?;
        Ok(read)
    }
}
