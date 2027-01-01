//! Undo and redo. Each step is a whole character, which is a few kilobytes.

use super::file::Person;

/// How many steps back are kept.
const MOST: usize = 200;

#[derive(Debug, Clone)]
pub(crate) struct History {
    undo: Vec<Person>,
    redo: Vec<Person>,
    /// The character after the last finished change.
    last: Person,
}

impl History {
    pub(crate) fn new(person: Person) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            last: person,
        }
    }

    /// Makes a step when the character differs from the last one. The caller
    /// calls this once a frame, but not while a slider is dragged. So one
    /// drag is one step, whatever changed the character.
    pub(crate) fn note(&mut self, person: &Person) -> bool {
        if *person == self.last {
            return false;
        }
        self.undo
            .push(std::mem::replace(&mut self.last, person.clone()));
        if self.undo.len() > MOST {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    pub(crate) fn undo(&mut self, person: &mut Person) -> bool {
        self.note(person);
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.redo
            .push(std::mem::replace(&mut self.last, before.clone()));
        *person = before;
        true
    }

    pub(crate) fn redo(&mut self, person: &mut Person) -> bool {
        if self.note(person) {
            return false;
        }
        let Some(after) = self.redo.pop() else {
            return false;
        };
        self.undo
            .push(std::mem::replace(&mut self.last, after.clone()));
        *person = after;
        true
    }

    pub(crate) fn steps(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}
