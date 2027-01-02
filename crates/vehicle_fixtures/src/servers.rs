//! What the checks in `vehicle_probes::servers` and in other crates begin with.

use universe_host::handoff::{Memory, Store};

/// A disk that can stop to work.
#[derive(Default)]
pub struct Drive {
    pub files: Memory,
    pub is_broken: bool,
}

impl Store for Drive {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        match self.is_broken {
            true => Err("the disk is full".to_string()),
            false => self.files.put(name, bytes),
        }
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.files.get(name)
    }

    fn names(&self) -> Result<Vec<String>, String> {
        self.files.names()
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.files.remove(name)
    }
}
