//! The action queue of 4 slots (spec section 1.2).
//!
//! Slot 0 holds the action the next round runs. A 5th action is ignored, as
//! in the original games: the player clears a slot first.

use mod_abi::NO_ID;

use crate::state::{ActorState, QUEUE_SLOTS, Slot, flags, kind, slot_flags};

impl ActorState {
    /// Adds `slot` at the end of the queue. Returns `false` when the queue
    /// is full, or the slot holds no action.
    pub fn push(&mut self, slot: Slot) -> bool {
        let len = usize::from(self.queue_len);
        if len >= QUEUE_SLOTS || slot.kind == kind::NONE || slot.kind > kind::LAST {
            return false;
        }
        self.queue[len] = slot;
        self.queue_len += 1;
        true
    }

    /// Removes the action at `index`. The actions after it move up one
    /// slot. Returns the removed action.
    pub fn cancel(&mut self, index: usize) -> Option<Slot> {
        let len = usize::from(self.queue_len);
        if index >= len {
            return None;
        }
        let removed = self.queue[index];
        self.queue.copy_within(index + 1..len, index);
        self.queue[len - 1] = Slot::default();
        self.queue_len -= 1;
        Some(removed)
    }

    /// Removes the front action.
    pub fn pop(&mut self) -> Option<Slot> {
        self.cancel(0)
    }

    /// Empties the queue.
    pub fn clear_queue(&mut self) {
        self.queue = [Slot::default(); QUEUE_SLOTS];
        self.queue_len = 0;
    }

    /// Clear All: empties the queue, drops the target and stops the
    /// automatic attack until the player picks a new target or action.
    /// Blows of a round that already began still land.
    pub fn clear_all(&mut self) {
        self.clear_queue();
        self.target = NO_ID;
        self.set(flags::AUTO_ATTACK, false);
    }

    /// Clears the queue and puts a move to `point_dm` in front.
    pub fn move_to(&mut self, point_dm: [i16; 3]) {
        self.clear_queue();
        self.set(flags::AUTO_ATTACK, false);
        self.push(Slot {
            kind: kind::MOVE,
            point_dm,
            ..Slot::default()
        });
    }

    /// Removes automatic and AI-scripted actions from the front of the queue
    /// so that a command the player gives always runs next. A walk to the old
    /// target stops counting as the module's walk. Returns `true` if any slot
    /// was dropped.
    pub fn drop_auto(&mut self) -> bool {
        let mut dropped = false;
        while self
            .front()
            .is_some_and(|slot| slot.flags & (slot_flags::AUTO | slot_flags::SCRIPT) != 0)
        {
            self.pop();
            self.set(flags::NAV | flags::MOVED, false);
            dropped = true;
        }
        dropped
    }

    /// Whether the queue holds at least one command explicitly queued by a
    /// player (neither `AUTO` nor `SCRIPT`).
    pub fn has_player_queue(&self) -> bool {
        let len = usize::from(self.queue_len).min(QUEUE_SLOTS);
        self.queue[..len]
            .iter()
            .any(|slot| slot.flags & (slot_flags::AUTO | slot_flags::SCRIPT) == 0)
    }

    /// Marks that the module just gave the character a navigation goal.
    pub fn start_nav(&mut self) {
        self.set(flags::NAV, true);
        self.set(flags::MOVED, false);
        self.nav_wait = 0;
    }

    /// Follows the walk the module ordered. The walk counts as running from
    /// the order until the character has moved and stopped again. A walk
    /// that has not started after `NAV_PATIENCE` steps counts as failed, so
    /// the module may order it again.
    pub fn follow_nav(&mut self, moving: bool) {
        if !self.has(flags::NAV) {
            return;
        }
        if moving {
            self.set(flags::MOVED, true);
            self.nav_wait = 0;
        } else if self.has(flags::MOVED) || self.nav_wait >= NAV_PATIENCE {
            self.set(flags::NAV | flags::MOVED, false);
            self.nav_wait = 0;
        } else {
            self.nav_wait += 1;
        }
    }
}

/// How many steps the module waits for an ordered walk to start.
const NAV_PATIENCE: u8 = 10;
