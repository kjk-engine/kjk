//! Tells where the time of the cloth goes.

use std::time::Instant;

/// How long each part of the work took, in milliseconds, since `Drape::watch`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    /// The bones, and the guide points on their way before anything stops them.
    pub pose: f32,
    /// The skin near the cloth, and the search for the limbs next to it.
    pub skin: f32,
    /// The surfaces that the samples meet.
    pub contacts: f32,
    /// The passes over the lengths and the contacts.
    pub passes: f32,
    /// The points of the fine meshes.
    pub drawing: f32,
}

/// Adds up the time while somebody asks for it.
#[derive(Debug, Clone, Default)]
pub(super) struct Clock(Option<(Instant, Spent)>);

impl Clock {
    /// Starts at 0, or stops.
    pub(super) fn watch(&mut self, on: bool) {
        self.0 = on.then(|| (Instant::now(), Spent::default()));
    }

    pub(super) fn spent(&self) -> Spent {
        self.0
            .as_ref()
            .map(|own| own.1)
            .unwrap_or_else(Spent::default)
    }

    /// Leaves out the time since the last call.
    #[inline]
    pub(super) fn skip(&mut self) {
        if let Some((last, _)) = &mut self.0 {
            *last = Instant::now();
        }
    }

    /// Adds the time since the last call to one part.
    #[inline]
    pub(super) fn lap(&mut self, part: impl FnOnce(&mut Spent) -> &mut f32) {
        if let Some((last, spent)) = &mut self.0 {
            let now = Instant::now();
            *part(spent) += (now - *last).as_secs_f32() * 1e3;
            *last = now;
        }
    }
}
