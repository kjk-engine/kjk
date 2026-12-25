//! Those of a cell who came from another cell, in the cell form (`rows`).
//!
//! A client has the level of the cell. That level lacks the facts of a creature
//! that another module placed. So the host sends these facts beside the rows. A
//! cell without visitors has no byte about them, and neither has a cell whose
//! visitors are those of the base.
//!
//! ```text
//! state    = [visitors] frame ...
//! visitors = the byte VISITORS, then the blob of `sim::Visitors` against the
//!            base's
//! ```

use std::sync::Arc;

use sim::{EntityPart, Kind, SimId, Snapshot, Visitor, Visitors};

use super::{CodecError, Reader, decode_blob, encode_blob};

/// The byte before the visitors. Without them a state begins with the tag of
/// the frame's blob, and no blob has this tag.
const VISITORS: u8 = 5;

/// The most visitors of one cell that a client is sent.
pub const MAX_SENT_VISITORS: usize = 256;

/// The most bytes that these visitors take. A creature takes about 1 KiB.
pub const MAX_SENT_VISITOR_BYTES: usize = 1 << 20;

/// The visitors among the rows of a state, with their bytes. A copy shares
/// both.
#[derive(Debug, Clone, Default)]
pub(super) struct RowVisitors {
    pub who: Arc<Visitors>,
    pub bytes: Arc<[u8]>,
}

impl RowVisitors {
    /// Those of `visitors` whose rows are among `rows`. If they are the ones of
    /// `before`, it is a copy of that.
    pub fn among(visitors: &Visitors, rows: &[EntityPart], before: Option<&Self>) -> Self {
        let has = |who| rows.binary_search_by_key(&who, |row| row.id).is_ok();
        let here: Vec<Visitor> = (visitors.here.iter())
            .filter(|visitor| visitor.who.is_some_and(has))
            .cloned()
            .collect();
        if here.is_empty() {
            return Self::default();
        }
        match before {
            Some(before) if same(&before.who.here, &here) => before.clone(),
            _ => {
                let away = Vec::new();
                let who = Visitors { here, away };
                Self {
                    bytes: who.encode().into(),
                    who: Arc::new(who),
                }
            }
        }
    }

    /// The number of the visitor `id`. None when it is no visitor.
    pub fn number_of(&self, id: SimId) -> Option<u32> {
        let mut here = self.who.here.iter();
        let found = here.find(|visitor| visitor.who == Some(id));
        found.map(|visitor| visitor.number)
    }

    /// Appends the visitors against those of `base`, if they are not the same.
    pub fn put(&self, base: Option<&Self>, out: &mut Vec<u8>) {
        let before = base.map_or(&[][..], |base| &base.bytes);
        if *self.bytes != *before {
            out.push(VISITORS);
            encode_blob(Some(before), &self.bytes, out);
        }
    }

    /// Reads what [`Self::put`] wrote against `base`. Whoever was in the base
    /// already keeps the same facts in memory.
    pub fn take(input: &mut Reader, base: Option<&Self>) -> Result<Self, CodecError> {
        const WHAT: &str = "visitors";
        let none = Self::default();
        let base = base.unwrap_or(&none);
        let at = input.at;
        if input.bytes.get(at) != Some(&VISITORS) {
            return Ok(base.clone());
        }
        input.at += 1;
        let bytes = decode_blob(input, Some(&base.bytes), WHAT)?;
        let wrong = CodecError::Invalid { what: WHAT, at };
        if bytes.len() > MAX_SENT_VISITOR_BYTES {
            return Err(wrong);
        }
        let mut who = Visitors::decode(&bytes).map_err(CodecError::Snapshot)?;
        if who.here.len() > MAX_SENT_VISITORS || !who.away.is_empty() {
            return Err(wrong);
        }
        for visitor in &mut who.here {
            let had = base
                .who
                .here
                .binary_search_by_key(&visitor.number, |had| had.number);
            if let Some(had) = had.ok().map(|at| &base.who.here[at])
                && had.facts == visitor.facts
            {
                visitor.facts.clone_from(&had.facts);
            }
        }
        Ok(Self {
            who: Arc::new(who),
            bytes: bytes.into(),
        })
    }

    /// Whether each of them is an object of `snapshot` with this number, and
    /// its facts are those of such an object.
    pub fn fit(&self, snapshot: &Snapshot) -> bool {
        self.who.here.iter().all(|visitor| {
            let entity = visitor.who.and_then(|who| snapshot.get(who));
            let Some(Kind::Object(kind, number)) = entity.map(|entity| entity.kind) else {
                return false;
            };
            number == visitor.number
                && (visitor.facts.as_ref()).is_none_or(|facts| facts.kind == kind)
        })
    }
}

/// Whether both are the same visitors, with the same facts in memory.
fn same(before: &[Visitor], now: &[Visitor]) -> bool {
    let facts = |visitor: &Visitor| visitor.facts.as_ref().map(Arc::as_ptr);
    before.len() == now.len()
        && (before.iter().zip(now)).all(|(before, now)| {
            (before.number, before.who, facts(before)) == (now.number, now.who, facts(now))
        })
}
