//! The encoding jobs of the net thread. `Server::poll_encode_job` returns them,
//! they run without the lock of the server, and `Server::finish_encode` takes
//! the results.

use super::cells_job::{CellsDone, CellsJob};
use super::{ClassicDone, ClassicJob};

/// The encoding of what is due to one player in the classic form, or to all
/// players in one cell in the cell form.
#[derive(Debug)]
pub struct EncodeJob(pub(super) Work);

#[derive(Debug)]
pub(super) enum Work {
    Classic(Box<ClassicJob>),
    Cells(CellsJob),
}

/// The finished bytes of an `EncodeJob`.
#[derive(Debug)]
pub struct EncodedJob(pub(super) Finished);

#[derive(Debug)]
pub(super) enum Finished {
    Classic(Box<ClassicDone>),
    Cells(CellsDone),
}

impl EncodeJob {
    /// Whether the job makes a keyframe, which takes much longer than a
    /// difference.
    pub fn is_keyframe(&self) -> bool {
        match &self.0 {
            Work::Classic(job) => job.is_keyframe(),
            Work::Cells(job) => job.is_keyframe(),
        }
    }

    /// How many players the job makes a send for.
    pub fn receivers(&self) -> usize {
        match &self.0 {
            Work::Classic(_) => 1,
            Work::Cells(job) => job.targets.len(),
        }
    }

    pub fn run(self) -> EncodedJob {
        EncodedJob(match self.0 {
            Work::Classic(job) => Finished::Classic(Box::new(job.run())),
            Work::Cells(job) => Finished::Cells(job.run()),
        })
    }
}
