//! The fits of the hilts to the bodies (`loose_wear::hilt::fit`), each worked
//! out once (`of`).

use std::sync::Mutex;

use loose_wear::hilt::fit::unfitted;
pub use loose_wear::hilt::fit::{Fit, fit};

use super::{HiltStowShape, HipRig};

/// What tells one fit from another: the rig (where it is kept, where its
/// right belt loop is and how many triangles its skin has), the side, and
/// the hilt's kind, length, radius and loop.
type Key = (usize, u32, usize, usize, u8, [u32; 3]);

/// The fits worked out so far, and `None` for each one that `FITTER` is to
/// work out.
static FITTED: Mutex<Vec<(Key, Option<Fit>)>> = Mutex::new(Vec::new());

fn key(rig: &HipRig, shape: &HiltStowShape, side: usize) -> Key {
    (
        std::ptr::from_ref(rig) as usize,
        rig.belt[0].x.to_bits(),
        rig.cloth.triangles().len(),
        side,
        shape.kind as u8,
        [shape.length, shape.radius, shape.d_above].map(f32::to_bits),
    )
}

fn known(key: &Key) -> Option<Fit> {
    FITTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(known, _)| known == key)
        .and_then(|&(_, fit)| fit)
}

fn keep(key: Key, fit: Fit) {
    let mut fitted = FITTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match fitted.iter_mut().find(|(known, _)| *known == key) {
        Some((_, kept)) => *kept = Some(fit),
        None => fitted.push((key, Some(fit))),
    }
}

/// The fit of `shape` on `side` of `rig` (`fit`), worked out once for each
/// body and hilt. A fit takes 20 milliseconds or more, so what is drawn asks
/// `ready` first.
pub fn of(rig: &HipRig, shape: &HiltStowShape, side: usize) -> Fit {
    let key = key(rig, shape, side);
    known(&key).unwrap_or_else(|| {
        let fit = fit(rig, shape, side);
        keep(key, fit);
        fit
    })
}

static FITTER: crate::worker::Worker = crate::worker::Worker::new("hilt fit");

/// Whether the fit of `shape` on `side` of `rig` is known, so that `of`
/// takes no time. The first call has a thread work it out (`FITTER`).
pub fn ready(rig: &'static HipRig, shape: &HiltStowShape, side: usize) -> bool {
    let key = key(rig, shape, side);
    {
        let mut fitted = FITTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, fit)) = fitted.iter().find(|(known, _)| *known == key) {
            return fit.is_some();
        }
        fitted.push((key, None));
    }
    let shape = *shape;
    FITTER.run(move || {
        let fit = crate::crash::catch_panic(|| fit(rig, &shape, side)).unwrap_or_else(|error| {
            // Without any fit the hilt would stay hidden for good.
            bevy::log::error!("a hilt hangs from its measured place, as its fit panicked: {error}");
            unfitted(rig, &shape, side)
        });
        keep(key, fit);
    });
    false
}
