//! How much memory the conversions of this program use together.
//!
//! A small file of a mod can need several hundred megabytes. Each conversion
//! says how much it needs before it reserves anything, and it waits until the
//! conversions on the other threads leave that much.

use std::sync::{Condvar, Mutex, PoisonError};

/// The most memory that all conversions of this program use together, in
/// bytes.
pub const MOST: u64 = 1 << 30;

/// The memory of this program's conversions.
pub(crate) static CONVERSIONS: Memory = Memory::new(MOST);

/// An amount of memory that several threads take parts of.
pub struct Memory {
    all: u64,
    free: Mutex<u64>,
    changed: Condvar,
}

/// A part of the memory. It is free again when this value is dropped.
pub struct Held<'a> {
    memory: &'a Memory,
    bytes: u64,
}

impl Memory {
    pub const fn new(all: u64) -> Memory {
        Memory {
            all,
            free: Mutex::new(all),
            changed: Condvar::new(),
        }
    }

    /// Takes `bytes`, and waits until that much is free. A thread must not
    /// take a second part before it drops its first one. The error is a
    /// message for a file that needs more than there is.
    pub fn hold(&self, bytes: u64) -> Result<Held<'_>, String> {
        if bytes > self.all {
            return Err(format!(
                "it takes {} MB of memory to convert the file. kjk uses at most {} MB",
                bytes.div_ceil(1 << 20),
                self.all >> 20
            ));
        }
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let mut free = (self.changed)
            .wait_while(free, |free| *free < bytes)
            .unwrap_or_else(PoisonError::into_inner);
        *free -= bytes;
        Ok(Held {
            memory: self,
            bytes,
        })
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let free = self.memory.free.lock();
        *free.unwrap_or_else(PoisonError::into_inner) += self.bytes;
        self.memory.changed.notify_all();
    }
}
