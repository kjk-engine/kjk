//! Records by their number, for lookups that crafts make many times in a tick.

use sim_core::InternId;

/// Records by their number.
///
/// The number of a record comes from its name, so the numbers are spread evenly. The
/// first bits of a number say about where in the list the record is. A lookup thus takes
/// as long with thousands of records as with a few.
#[derive(Debug, Clone)]
pub(crate) struct ById<T> {
    /// By rising number once [`Self::settle`] ran.
    list: Vec<(InternId, T)>,
    /// For each value of the first bits, where the first record with this value or a
    /// higher one is. It is empty until [`Self::settle`] ran.
    starts: Vec<u32>,
    /// How far a number is moved to the right for its first bits.
    shift: u32,
}

impl<T> Default for ById<T> {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            starts: Vec::new(),
            shift: u64::BITS - 1,
        }
    }
}

impl<T> ById<T> {
    /// Adds a record. [`Self::settle`] has to run after the last one. A second record with
    /// the same number takes the place of the first.
    pub fn insert(&mut self, id: InternId, value: T) {
        self.starts.clear();
        self.list.push((id, value));
    }

    /// Makes the lookups quick.
    pub fn settle(&mut self) {
        // The last one of those with the same number stays.
        self.list.reverse();
        self.list.sort_by_key(|(id, _)| *id);
        self.list.dedup_by_key(|(id, _)| *id);
        let bits = (2 * self.list.len())
            .next_power_of_two()
            .ilog2()
            .clamp(1, 20);
        self.shift = u64::BITS - bits;
        let mut at = 0;
        self.starts = (0..1_u64 << bits)
            .map(|first| {
                while (self.list.get(at)).is_some_and(|(id, _)| id.0 >> self.shift < first) {
                    at += 1;
                }
                at as u32
            })
            .collect();
    }

    pub fn get(&self, id: InternId) -> Option<&T> {
        let Some(start) = self.starts.get((id.0 >> self.shift) as usize) else {
            let mut last = self.list.iter().rev();
            return last.find(|(own, _)| *own == id).map(|(_, value)| value);
        };
        (self.list[*start as usize..].iter())
            .take_while(|(own, _)| *own <= id)
            .find(|(own, _)| *own == id)
            .map(|(_, value)| value)
    }

    pub fn contains_key(&self, id: InternId) -> bool {
        self.get(id).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.list.iter().map(|(_, value)| value)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.list.iter_mut().map(|(_, value)| value)
    }
}
