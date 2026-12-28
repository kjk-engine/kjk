//! The seats' answers: picks, marks, asks, leaving, the host's requests.

use super::*;

impl Step<'_> {
    /// The player takes reply `nth` of those offered.
    pub(super) fn pick(&mut self, id: u32, nth: usize) {
        let now = self.view.now_ms;
        let library = self.library;
        let Some(at) = self.state.talk.index(id) else {
            return;
        };
        let (owner, pc, dialog, reply) = {
            let c = &self.state.talk.conversations[at];
            let Some(reply) = c.replies.get(nth) else {
                return;
            };
            (c.owner, c.pc, c.dialog.clone(), *reply)
        };
        let Some(dlg) = library.dialogue(&dialog) else {
            return;
        };
        self.state.talk.conversations[at].locked |=
            story_with_rules(library, dlg, reply, self.book);
        self.line(Line::Picked {
            ms: now,
            id,
            dialog: dialog.clone(),
            reply,
        });
        let node = &dlg.replies[reply as usize];
        // A reply said is a line of the player's (S2); a silent one, taken
        // as an entry's line ends, is none.
        if !says_nothing(library, node) {
            let c = &mut self.state.talk.conversations[at];
            c.angle = c.reply_angle(dlg, reply);
            let c = &self.state.talk.conversations[at];
            let player = self.player(c);
            let listener = self.listener_for(node, player, c, player);
            self.says(at, player, listener);
            let seq = self
                .state
                .talk
                .picked
                .as_ref()
                .map_or(1, |last| last.seq.wrapping_add(1).max(1));
            self.state.talk.picked = Some(PickedReply {
                seq,
                id,
                dialog: dialog.clone(),
                reply,
                by: player,
            });
        }
        self.progress(node);
        self.node_fade(&node.fade);
        let assigned = self.out.assigned.len();
        for call in [&node.script, &node.script2] {
            self.call_action(call, id, owner, pc);
        }
        let next = node
            .links
            .iter()
            .filter(|link| (link.index as usize) < dlg.entries.len())
            .find(|link| {
                self.speaker_here(dlg, link.index, owner) && self.holds(link, id, owner, pc)
            })
            .map(|link| link.index);
        match next {
            // What the reply's scripts assigned is queued before the next
            // line's script queues its own (`Step::run_assigned`). If that
            // paused the conversation (`ActionPauseConversation`, e.g. a
            // fade-out script on a transition reply), hold showing the next
            // entry until `ActionResumeConversation` runs (`pass::advance`).
            Some(entry) => {
                self.run_assigned(assigned);
                if let Some(at) = self.state.talk.index(id)
                    && self.state.talk.conversations[at].on_hold()
                {
                    let c = &mut self.state.talk.conversations[at];
                    c.replies.clear();
                    c.marks.clear();
                    c.shown_ms = 0;
                    c.until_ms = u64::MAX;
                    self.state.talk.pending_entry.insert(id, entry);
                } else {
                    self.show(id, entry);
                }
            }
            None => self.end(id, false),
        }
    }

    /// The body `by` takes reply `nth` of conversation `id` (its pick, the
    /// first answer this step). Where the reply is shown first
    /// (`shows_chosen`), it only starts the shown reply (issue 637): it is
    /// shown to every player in the conversation, a story reply locks the
    /// conversation at once, and nothing of it runs until the shown reply
    /// ends (`run_chosen`). Otherwise it runs at once (`pick`).
    pub(super) fn choose(&mut self, id: u32, nth: usize, by: ObjectId) {
        let (now, library) = (self.view.now_ms, self.library);
        let Some(at) = self.state.talk.index(id) else {
            return;
        };
        let c = &self.state.talk.conversations[at];
        let found = (c.replies.get(nth).copied())
            .zip(library.dialogue(&c.dialog))
            .and_then(|(reply, dlg)| Some((reply, dlg, u8::try_from(nth).ok()?)));
        let Some((reply, dlg, place)) = found.filter(|_| self.shows_chosen(at, nth)) else {
            self.pick(id, nth);
            return;
        };
        let node = &dlg.replies[reply as usize];
        let until_ms = now + chosen_ms_with_rules(library, node, self.book);
        let locked = story_with_rules(library, dlg, reply, self.book);
        let c = &mut self.state.talk.conversations[at];
        c.locked |= locked;
        c.marks.clear();
        c.chosen = Some(Chosen {
            nth: place,
            by,
            from_ms: now,
            until_ms,
        });
        let line = Line::Shown {
            ms: now,
            id,
            dialog: c.dialog.clone(),
            reply,
            by,
        };
        self.line(line);
    }

    /// Whether reply `nth` of the conversation at `at` is shown before it
    /// runs (issue 637): the host shows chosen replies (`Talk::hide_replies`
    /// off), more than one player is in the conversation (a party one holds
    /// every seat, a player's own its listener and those joined), and the
    /// reply has words (`says_nothing`). A player alone sees nothing new.
    fn shows_chosen(&self, at: usize, nth: usize) -> bool {
        let (view, talk) = (self.view, &self.state.talk);
        let c = &talk.conversations[at];
        let players = match c.party {
            true => view.seats.len(),
            false => std::iter::once(&c.listener)
                .chain(&c.joined)
                .filter(|body| view.seat_of(**body).is_some())
                .count(),
        };
        let worded = (c.replies.get(nth))
            .zip(
                self.library
                    .dialogue(&c.dialog)
                    .filter(|dlg| !is_computer(dlg)),
            )
            .and_then(|(reply, dlg)| dlg.replies.get(*reply as usize))
            .is_some_and(|node| !says_nothing(self.library, node));
        !talk.hide_replies && view.together() && players > 1 && worded
    }

    /// The reply conversation `id` shows (`Conversation::chosen`) runs now,
    /// as it would have when it was taken (`pick`): its time is over, a
    /// player skipped it, or the conversation is cut short.
    pub(super) fn run_chosen(&mut self, id: u32) {
        let Some(at) = self.state.talk.index(id) else {
            return;
        };
        if let Some(chosen) = self.state.talk.conversations[at].chosen.take() {
            self.pick(id, usize::from(chosen.nth));
        }
    }

    /// The line has played: its replies chosen (`offer_replies`), take the
    /// silent reply, end, or wait. The replies offered start a line (S2):
    /// the player's, to the one who spoke (`listener_now`), the pair before
    /// it kept, filmed by the first reply's angle (S6).
    pub(super) fn played(&mut self, id: u32) {
        self.offer_replies(id);
        let Some(at) = self.state.talk.index(id) else {
            return;
        };
        let c = &mut self.state.talk.conversations[at];
        c.until_ms = u64::MAX;
        if c.auto {
            self.pick(id, 0);
        } else if c.replies.is_empty() {
            self.end(id, false);
        } else {
            let spoke = c.speaker;
            c.listener_now = spoke;
            if let Some(dlg) = self.library.dialogue(&c.dialog) {
                c.angle = c.reply_angle(dlg, c.replies[0]);
            }
            let player = self.player(&self.state.talk.conversations[at]);
            self.face_pair(at, player, spoke);
        }
    }

    /// The conversation an answer by `by` (a seat's body, `INVALID` for a
    /// watching seat) is for, and whether `by` is its listener (the host's
    /// two bodies one): the one `by` stands in (R3), else the one holding
    /// every seat (R1). One on hold (`Conversation::on_hold`) takes no
    /// answer and no mark.
    pub(super) fn answers(&self, by: ObjectId) -> Option<(usize, bool)> {
        let (talk, host) = (&self.state.talk.conversations, self.host());
        let listens =
            |c: &Conversation| c.listener == by || host.contains(&by) && host.contains(&c.listener);
        let stands = talk
            .iter()
            .position(|c| by != ObjectId::INVALID && c.holds(by));
        let (at, own) = match stands {
            Some(at) => (at, listens(&talk[at])),
            None => {
                let at = talk.iter().position(|c| c.party)?;
                (at, by != ObjectId::INVALID && listens(&talk[at]))
            }
        };
        (!talk[at].on_hold()).then_some((at, own))
    }

    /// Seat `seat`, its body `by`, points at reply `nth` of the
    /// conversation it answers (`answers`, I30 P6): a marker everyone in it
    /// sees, never an answer. A place past those offered, or a line whose
    /// one reply is silent, marks nothing.
    pub(super) fn mark(&mut self, seat: u8, by: ObjectId, nth: u8) {
        let Some((at, _)) = self.answers(by) else {
            return;
        };
        let c = &mut self.state.talk.conversations[at];
        let Some(&reply) = c.replies.get(usize::from(nth)) else {
            return;
        };
        // A reply shown before it runs takes no mark (issue 637).
        if c.auto || c.chosen.is_some() || c.marks.insert(seat, nth) == Some(nth) {
            return;
        }
        let line = Line::Marked {
            ms: self.view.now_ms,
            id: c.id,
            dialog: c.dialog.clone(),
            seat,
            reply,
        };
        self.line(line);
    }

    /// Whether `by` waits for the host to approve its reply on a computer's
    /// screen. Its mark names that reply (`request` runs the one marked), so
    /// pointing at another meanwhile must not move it. Picking another does.
    pub(super) fn asks_computer(&self, by: ObjectId) -> bool {
        by != ObjectId::INVALID
            && self.state.talk.conversations.iter().any(|c| {
                c.asking == by && self.library.dialogue(&c.dialog).is_some_and(is_computer)
            })
    }

    /// `by` picked a story reply of the conversation at `at`, where no PC
    /// stands: it asks the host in (R5), unless another asks already.
    pub(super) fn ask(&mut self, at: usize, by: ObjectId) {
        let c = &mut self.state.talk.conversations[at];
        if c.asking != ObjectId::INVALID {
            return;
        }
        c.asking = by;
        let line = Line::Asked {
            ms: self.view.now_ms,
            id: c.id,
            by,
        };
        self.line(line);
    }

    /// Seat `seat`, its body `by`, leaves the conversation at `at` it
    /// answers (`answers`; `own` when `by` is its listener), R6. Unlocked,
    /// its listener ends it cut short (`EndConverAbort`). One joined to a
    /// player's own steps out, its mark and its request going with it,
    /// locked or not (issue 636): only its listener's leaving could cut the
    /// story short. A locked one left by its listener, or a party one left
    /// by anyone but its listener, is refused: a party one holds every seat
    /// anyway.
    pub(super) fn leave(&mut self, seat: u8, by: ObjectId, (at, own): (usize, bool)) {
        let c = &mut self.state.talk.conversations[at];
        let refused = if c.locked && (own || c.party) {
            Some("locked")
        } else if c.party && !own {
            Some("the host's")
        } else {
            None
        };
        if let Some(why) = refused {
            let line = Line::Refused {
                ms: self.view.now_ms,
                dialog: c.dialog.clone(),
                why,
            };
            self.line(line);
        } else if own {
            let id = c.id;
            self.end(id, true);
        } else {
            c.step_out(by, Some(seat));
        }
    }

    /// The host's two bodies (`View::host`).
    pub(super) fn host(&self) -> [ObjectId; 2] {
        self.view.host(&self.state.party)
    }

    /// The body a conversation's lines are said to where no other listens
    /// (`listener_for`), which says its replies and its `AnimList` names
    /// `player` (R2): its listener where that is a guest seat's body, else
    /// its PC, so one player leading through a companion is faced as before
    /// (the dialog camera frames the same, `play_view::talk_camera`).
    pub(super) fn player(&self, c: &Conversation) -> ObjectId {
        if self.view.guest_body(c.listener) {
            c.listener
        } else {
            c.pc
        }
    }

    /// The host's answer to the request to join conversation `id` (R5).
    /// While the party is in combat, or the host stands in another locked
    /// conversation, the request waits and the answer does nothing; so it
    /// does for one gone or not asking. For a computer conversation, accepting
    /// runs the guest's marked reply in place so the guest keeps the terminal
    /// and its own Computer Use or Repair rank, while refusing clears the
    /// request so the guest can choose another option or log out. For a
    /// spoken conversation, accepting hands it to the host (`hand_to_host`)
    /// and refusing cuts it short, locked or not.
    pub(super) fn request(&mut self, id: u32, accept: bool) {
        let talk = &self.state.talk;
        let Some(at) = talk
            .index(id)
            .filter(|&at| talk.conversations[at].asking != ObjectId::INVALID)
        else {
            return;
        };
        if self.host_locked_elsewhere(id) || self.view.in_combat {
            return;
        }
        let computer = self
            .library
            .dialogue(&talk.conversations[at].dialog)
            .is_some_and(is_computer);
        if computer {
            let c = &mut self.state.talk.conversations[at];
            let asker = std::mem::replace(&mut c.asking, ObjectId::INVALID);
            let nth = self
                .view
                .seat_of(asker)
                .and_then(|seat| c.marks.get(&seat).copied());
            c.marks.clear();
            if accept && let Some(nth) = nth {
                c.asker = asker;
                self.choose(id, usize::from(nth), asker);
            }
            return;
        }
        if !accept {
            self.end(id, true);
            return;
        }
        if let Some(asked) = self.hand_to_host(id, "the host joined another")
            && let Some(at) = self.state.talk.index(id)
        {
            self.state.talk.conversations[at].joined.push(asked);
        }
    }

    /// Conversation `id` becomes the party's, for the host to answer (R5,
    /// R12): the host's own conversations cut short (`why`; one it joined,
    /// it steps out of), the host's character its listener, every seat
    /// gathered to its owner but those in another player's own. A computer's
    /// screen becomes the host's own instead, used by the body the host acts
    /// through (`computer_user`), and gathers nobody. One that began where
    /// time never stops only gets the host as its listener. The listener
    /// before; `None` when an end script ended it too.
    pub(super) fn hand_to_host(&mut self, id: u32, why: &'static str) -> Option<ObjectId> {
        let host = self.host();
        let own: Vec<u32> = self
            .state
            .talk
            .conversations
            .iter()
            .filter(|c| c.id != id && host.contains(&c.listener))
            .map(|c| c.id)
            .collect();
        self.cut(own, why);
        let is_private_rule = self.is_private_rule();
        let talk = &mut self.state.talk;
        let at = talk.index(id)?;
        for c in &mut talk.conversations {
            c.joined.retain(|body| !host.contains(body));
        }
        let c = &mut talk.conversations[at];
        let computer = self.library.dialogue(&c.dialog).is_some_and(is_computer);
        let [character, acting] = host;
        let user = if computer { acting } else { character };
        let before = std::mem::replace(&mut c.listener, user);
        if computer {
            c.asker = user;
        }
        c.party = !computer && !c.runs_on && !is_private_rule;
        c.asking = ObjectId::INVALID;
        if c.party {
            self.out.changes.push(crate::script::Change::Gather {
                around: c.owner,
                who: crate::script::Gathered::Everyone,
            });
            self.close_stores();
        }
        Some(before)
    }
}
