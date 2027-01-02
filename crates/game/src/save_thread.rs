//! A save that is encoded and written beside the game.
//!
//! The mods of a profile can keep 32 MiB in the tables of a save. Encoding and writing them takes
//! much longer than a frame. The host only copies what the world holds, which is a list of shared
//! pages, and a thread of its own does the rest.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use bevy::log::{info, warn};

/// Where a save goes. It is a slot (a new number without one), or the autosaves.
pub(crate) enum Slot {
    Named(Option<String>),
    Auto,
}

/// Another file of a save, which names the save's world by its hash. The thread makes and writes
/// it when the world is on the disk, so no such file names a world that is not there.
pub(crate) struct Beside {
    pub(crate) file: &'static str,
    pub(crate) bytes: Box<dyn FnOnce(blake3::Hash) -> Vec<u8> + Send>,
}

/// Everything that a save needs. Nothing in it changes when the game goes on.
pub(crate) struct Task {
    pub(crate) save: sim::Save,
    pub(crate) level: sim::Level,
    pub(crate) root: PathBuf,
    pub(crate) slot: Slot,
    pub(crate) meta: saves::Meta,
    /// The picture that is written beside the save.
    pub(crate) shot: Option<Arc<crate::save_shot::Picture>>,
    pub(crate) beside: Option<Beside>,
    /// The thread waits for this before it writes. Only a check sets it.
    #[cfg(feature = "probes")]
    pub(crate) gate: Option<Arc<std::sync::Mutex<()>>>,
}

/// A save that is on the disk.
pub(crate) struct Stored {
    pub(crate) id: String,
    pub(crate) meta: saves::Meta,
    /// The save without what only the host knows, for the other players.
    pub(crate) copy: Vec<u8>,
}

/// Who asked for a save.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The player. The request can come from a screen.
    Player { on_screen: bool },
    /// The game, for an autosave.
    Game,
}

impl Task {
    pub(crate) fn run(self) -> Result<Stored, String> {
        let Self {
            save,
            level,
            root,
            slot,
            meta,
            shot,
            beside,
            #[cfg(feature = "probes")]
            gate,
        } = self;
        #[cfg(feature = "probes")]
        if let Some(gate) = gate {
            drop(gate.lock());
        }
        let (tick, hash) = (save.snapshot.tick, save.snapshot.hash());
        let world = save.encode();
        let copy = save.encode_without_authority();
        let story = saves::Story::of(&save, &level);
        let id = match slot {
            Slot::Named(slot) => {
                saves::write_encoded(&root, slot.as_deref(), &world, &meta, Some(&story))?
            }
            Slot::Auto => saves::write_auto(&root, &world, &meta, Some(&story))?,
        };
        // The screenshot beside the save, which the save screens show. The save's folder is new,
        // so a screenshot of an earlier save in the same slot is gone.
        if let Some(shot) = shot.as_deref()
            && let Err(why) = saves::write_shot(&root, &id, ui::assets::SHOT_FILE, &shot.png)
        {
            warn!(target: "saves", id, "the save's screenshot is not written: {why}");
        }
        // The whole save's hash (the VM's state too): a load of it says the same (`play::load`).
        let bytes = blake3::hash(&world);
        if let Some(beside) = beside {
            saves::write_shot(&root, &id, beside.file, &(beside.bytes)(bytes))?;
        }
        info!(target: "saves", id, tick, %hash, save = %bytes, "saved");
        Ok(Stored { id, meta, copy })
    }
}

/// A save on its way to the disk. When it is dropped, it waits until the save is written, so the
/// end of a session loses no save.
pub(crate) struct Writing {
    asker: Asker,
    thread: Option<JoinHandle<Result<Stored, String>>>,
    done: Option<Result<Stored, String>>,
}

impl Writing {
    pub(crate) fn start(task: Task, asker: Asker) -> Result<Self, String> {
        let thread = std::thread::Builder::new().name("kjk-save".to_string());
        let thread = thread
            .spawn(move || task.run())
            .map_err(|why| format!("The game cannot be saved: {why}"))?;
        Ok(Self {
            asker,
            thread: Some(thread),
            done: None,
        })
    }

    pub(crate) fn is_done(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits until the save is written or has failed.
    pub(crate) fn wait(&mut self) {
        if let Some(thread) = self.thread.take() {
            let failed = |_| Err("The game cannot be saved, because the save failed.".to_string());
            self.done = Some(thread.join().unwrap_or_else(failed));
        }
    }

    /// Waits like [`Self::wait`], and gives who asked and what came of it.
    pub(crate) fn finish(mut self) -> (Asker, Result<Stored, String>) {
        self.wait();
        let done = self.done.take();
        let done = done.unwrap_or_else(|| Err("The game was not saved.".to_string()));
        (self.asker, done)
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.wait();
        if let Some(Err(why)) = &self.done {
            warn!(target: "saves", "not saved: {why}");
        }
    }
}
