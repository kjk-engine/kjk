//! kjk: timestamps for every pass, with no code in the passes themselves.
//!
//! kjk's perf server times each render and compute pass of a frame. A pass
//! that asks for no timestamps of its own is given a pair from a query set
//! that kjk made under the label `LABEL`: one timestamp where the pass
//! starts and one where it ends. kjk opens a frame's range of queries
//! (`open`) before the frame records its passes, and takes the list of
//! passes that were given a pair (`close`) before it resolves the range.
//! While no range is open, passes are left as they are and this costs one
//! atomic load per pass.

use alloc::{
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use core::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

use crate::command::ArcPassTimestampWrites;
use crate::device::Device;
use crate::resource::QuerySet;

/// The label of the query set that passes take their pairs from.
pub const LABEL: &str = "kjk_auto_pass_times";

static OPEN: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = parking_lot::const_mutex(State {
    set: None,
    frame: None,
});

struct State {
    /// Weak, so that the set does not keep its device alive.
    set: Option<Weak<QuerySet>>,
    frame: Option<Frame>,
}

struct Frame {
    next: u32,
    end: u32,
    passes: Vec<(String, u32)>,
    /// Passes that found the range full.
    missed: u32,
}

/// Keeps the query set made under `LABEL`.
pub(crate) fn register(set: &Arc<QuerySet>) {
    STATE.lock().set = Some(Arc::downgrade(set));
}

/// Opens a frame's range: passes take pairs from query `first` on, up to
/// `first + count`. Any range still open is dropped.
pub fn open(first: u32, count: u32) {
    let mut state = STATE.lock();
    if state.set.as_ref().and_then(Weak::upgrade).is_none() {
        return;
    }
    state.frame = Some(Frame {
        next: first,
        end: first + count,
        passes: Vec::new(),
        missed: 0,
    });
    OPEN.store(true, Ordering::Release);
}

/// Closes the open range. Gives each pass that took a pair, as its label and
/// the index of its first query (its second is the next one), and the
/// number of passes that found the range full.
pub fn close() -> (Vec<(String, u32)>, u32) {
    OPEN.store(false, Ordering::Release);
    let mut state = STATE.lock();
    state
        .frame
        .take()
        .map_or((Vec::new(), 0), |frame| (frame.passes, frame.missed))
}

/// The pair of a pass labelled `label` on `device` that asked for no
/// timestamps, while a range is open. A pass on another device than the
/// set's gets none.
pub(crate) fn take(label: Option<&str>, device: &Arc<Device>) -> Option<ArcPassTimestampWrites> {
    if !OPEN.load(Ordering::Acquire) {
        return None;
    }
    let mut state = STATE.lock();
    let set = state.set.as_ref()?.upgrade()?;
    if !Arc::ptr_eq(&set.device, device) {
        return None;
    }
    let frame = state.frame.as_mut()?;
    if frame.next + 2 > frame.end {
        frame.missed += 1;
        return None;
    }
    let first = frame.next;
    frame.next += 2;
    frame
        .passes
        .push((String::from(label.unwrap_or("unlabelled")), first));
    Some(ArcPassTimestampWrites {
        query_set: set,
        beginning_of_pass_write_index: Some(first),
        end_of_pass_write_index: Some(first + 1),
    })
}
