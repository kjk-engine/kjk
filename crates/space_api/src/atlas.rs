//! A catalogue that grows with the ships that travel in a generated galaxy.
//!
//! A generated galaxy has more star systems than a computer can hold. A game therefore begins
//! with the systems that records describe. A ship that is in a galaxy with a generator has
//! [`Charts`](sim_world::travel::Charts), which name the sectors that it is in or on its way to.
//! [`UniverseCatalog::charted`] makes the catalogue with every system of these sectors and of
//! the sectors around them. The same charts always give the same systems, on every computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use sim_core::InternId;

use crate::catalog::UniverseCatalog;
use crate::generator::{GeneratedGalaxies, MadeBy, sector_of};

/// Makes the catalogue with every system in the sectors of the galaxies. An error is a text with
/// everything that is wrong.
type Make = dyn Fn(&GeneratedGalaxies) -> Result<UniverseCatalog, String> + Send + Sync;

/// A catalogue that was made for some charts, or the note that it could not be made.
type Made = (Arc<GeneratedGalaxies>, Option<Weak<UniverseCatalog>>);

/// What all catalogues of one game have in common.
struct Atlas {
    make: Box<Make>,
    /// The catalogue with the systems of the records alone. It cannot grow.
    by_hand: Arc<UniverseCatalog>,
    /// The catalogues that are in use. The host and the clients of one program share them.
    made: Mutex<Vec<Made>>,
}

/// How a catalogue grows. Two catalogues with the same systems are equal, whatever is in here.
#[derive(Clone, Default)]
pub(crate) struct Growth {
    atlas: Option<Arc<Atlas>>,
    /// The charts that the catalogue was made for. A new game has none.
    of: Option<Arc<GeneratedGalaxies>>,
}

impl fmt::Debug for Growth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Growth").field("of", &self.of).finish()
    }
}

impl PartialEq for Growth {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The sectors in `charts`, and the 26 sectors around each of them.
fn with_neighbours(charts: &GeneratedGalaxies) -> BTreeSet<(InternId, [i32; 3])> {
    let mut all = BTreeSet::new();
    for (galaxy, [x, y, z]) in &charts.sectors {
        let around = |middle: &i32| middle.saturating_sub(1)..=middle.saturating_add(1);
        for x in around(x) {
            for y in around(y) {
                all.extend(around(z).map(|z| (*galaxy, [x, y, z])));
            }
        }
    }
    all
}

impl UniverseCatalog {
    /// Lets the catalogue of a new game grow. `make` makes it again with more systems. A
    /// catalogue in which no galaxy has a generator stays as it is.
    #[must_use]
    pub fn growing(
        mut self,
        make: impl Fn(&GeneratedGalaxies) -> Result<Self, String> + Send + Sync + 'static,
    ) -> Self {
        if self.generated_galaxies().next().is_some() {
            let atlas = Atlas {
                make: Box::new(make),
                by_hand: Arc::new(self.clone()),
                made: Mutex::default(),
            };
            self.growth.atlas = Some(Arc::new(atlas));
        }
        self
    }

    /// The charts that this catalogue was made for.
    pub fn charts(&self) -> Option<&Arc<GeneratedGalaxies>> {
        self.growth.of.as_ref()
    }

    /// Whether a galaxy has more systems than those in here.
    pub fn grows(&self) -> bool {
        self.growth.atlas.is_some()
    }

    /// The systems of the records alone. No ship changes this catalogue, so what flies on its
    /// own through the galaxy uses it.
    pub fn by_hand(self: &Arc<Self>) -> &Arc<Self> {
        let atlas = self.growth.atlas.as_ref();
        atlas.map_or(self, |atlas| &atlas.by_hand)
    }

    /// The catalogue for `charts`, or that of a new game when there are none. `None` when this
    /// catalogue is the right one already, or when no better one can be made.
    pub fn charted(&self, charts: Option<&Arc<GeneratedGalaxies>>) -> Option<Arc<Self>> {
        if self.growth.of.as_ref() == charts {
            return None;
        }
        let atlas = self.growth.atlas.as_ref()?;
        let Some(charts) = charts else {
            let mut all = Self::clone(&atlas.by_hand);
            all.growth.atlas = Some(Arc::clone(atlas));
            return Some(Arc::new(all));
        };
        let mut made = atlas.made.lock().unwrap_or_else(PoisonError::into_inner);
        made.retain(|(_, made)| made.as_ref().is_none_or(|made| made.strong_count() > 0));
        if let Some((_, known)) = made.iter().find(|(of, _)| of == charts) {
            return known.as_ref()?.upgrade();
        }
        let wanted = GeneratedGalaxies {
            made_by: charts.made_by.clone(),
            sectors: with_neighbours(charts),
        };
        let new = (atlas.make)(&wanted).map(|mut new| {
            new.growth = Growth {
                atlas: Some(Arc::clone(atlas)),
                of: Some(Arc::clone(charts)),
            };
            Arc::new(new)
        });
        let new = new
            .map_err(|why| eprintln!("universe: the generated star systems cannot be made: {why}"))
            .ok();
        made.push((Arc::clone(charts), new.as_ref().map(Arc::downgrade)));
        new
    }

    /// The charts of a ship that is in the `systems` or on its way to them. There are none when
    /// no generator fills their galaxies. A galaxy in `known` keeps the generator that it has
    /// there.
    pub fn charts_of(
        &self,
        systems: impl IntoIterator<Item = InternId>,
        known: &BTreeMap<String, MadeBy>,
    ) -> Option<GeneratedGalaxies> {
        let mut charts = GeneratedGalaxies::default();
        for system in systems {
            let Some(system) = self.system(system) else {
                continue;
            };
            let Some(galaxy) = system.record.galaxy.as_deref() else {
                continue;
            };
            let Some((name, made_by)) = self.made_by(InternId::of(galaxy)) else {
                continue;
            };
            let made_by = known.get(name).cloned().unwrap_or(made_by);
            charts.made_by.insert(name.to_string(), made_by);
            let sector = sector_of(system.record.galaxy_km);
            charts.sectors.insert((InternId::of(galaxy), sector));
        }
        (!charts.sectors.is_empty()).then_some(charts)
    }
}
