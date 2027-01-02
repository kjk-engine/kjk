//! The step's dialogue pass (`advance`) and what the engine asks of
//! conversations.

use super::*;

/// Who runs their end-of-conversation scripts as a conversation ends
/// normally (`Step::heard_end`).
#[derive(Clone, Copy)]
pub(super) enum Heard {
    /// Every creature and placeable of the area.
    Area,
    /// Its owner only: a one-liner's.
    Owner,
}

/// The step's dialogue pass: what the world did to those talking, starts
/// asked for, the players' picks, lines that have played or waited enough,
/// barks that are over, and a module left.
pub(in crate::script) fn advance(step: &mut Step) {
    let now = step.view.now_ms;
    // Damage first, then the bodies seats let go (R7, R12).
    for body in std::mem::take(&mut step.state.talk.hurt) {
        step.hurt(body);
    }
    for (body, why) in std::mem::take(&mut step.state.talk.released) {
        step.released(body, why);
    }
    // The first seat's own conversation moves to the body the seat acts
    // through now (`follow_lead`).
    step.follow_lead();
    for start in std::mem::take(&mut step.state.talk.asked) {
        step.begin(start);
    }
    let view = step.view;
    // The host's answers to requests (R5) go before the picks, so the host
    // answers one it accepts in the same step.
    for &(_, id, accept) in view.requests {
        step.request(id, accept);
    }
    // Pointing marks the conversation each seat answers (I30 P6). Marks go
    // first, so one sent with the answer that moves the line goes with
    // that line.
    for (&seat, answer) in view.picks {
        if let Pick::Point(nth) = answer.pick
            && !step.asks_computer(answer.by)
        {
            step.mark(seat, answer.by, nth);
        }
    }
    let (mains, lent) = (view.main_characters(&step.state.party), step.lent());
    let pc = |id: ObjectId| party_pc(&mains, lent, id);
    // The first answer wins: in seat order, one a conversation a step. A
    // leave is each seat's own, whoever answered.
    let mut answered = Vec::new();
    for (&seat, answer) in view.picks {
        let Some((at, own)) = step.answers(answer.by) else {
            continue;
        };
        if answer.pick == Pick::Leave {
            // Spent on the seat's watching, it leaves no conversation (R9a).
            if !step.left_watching.contains(&seat) {
                step.leave(seat, answer.by, (at, own));
            }
            continue;
        }
        let c = &step.state.talk.conversations[at];
        let (id, auto, waiting) = (c.id, c.auto, c.until_ms == u64::MAX);
        if answered.contains(&id) {
            continue;
        }
        // A reply shown before it runs takes no other answer (issue 637).
        // Any player in the conversation skips it once it has shown for
        // `SKIP_AFTER_MS`, its lines skippable or not: it has no voice and
        // shows only for the other players.
        let skip_after_ms = step.book.dialogue.lines.skip_after_ms;
        if let Some(chosen) = c.chosen {
            if answer.pick == Pick::Skip
                && answer.by != ObjectId::INVALID
                && now >= chosen.from_ms + skip_after_ms
            {
                answered.push(id);
                step.run_chosen(id);
            }
            continue;
        }
        let library = step.library;
        let skippable = super::skip_ends_line(library, c, now, skip_after_ms);
        // Its listener answers as soon as replies are offered (the line
        // played, `offer_replies`); another once the replies are up
        // (one sent for the line before, arriving late, takes nothing).
        let may =
            own || (answer.by != ObjectId::INVALID && waiting && now >= c.shown_ms + skip_after_ms);
        match answer.pick {
            Pick::Reply(nth) => {
                let Some(&reply) = c.replies.get(usize::from(nth)) else {
                    continue;
                };
                // A story reply is a PC's to take (I30 P6). Picked where no
                // PC stands, it asks the host in (R5); either way it marks.
                let moves = || {
                    library
                        .dialogue(&c.dialog)
                        .is_some_and(|dlg| story_with_rules(library, dlg, reply, step.book))
                };
                if !auto && may {
                    if pc(answer.by) || !moves() {
                        answered.push(id);
                        step.state.talk.conversations[at].asker = answer.by;
                        step.choose(id, usize::from(nth), answer.by);
                        continue;
                    }
                    let stands = std::iter::once(&c.listener).chain(&c.joined);
                    if !stands.copied().any(pc) {
                        step.ask(at, answer.by);
                    }
                }
                if may || waiting {
                    step.mark(seat, answer.by, nth);
                }
            }
            Pick::Skip if skippable && answer.by != ObjectId::INVALID => {
                answered.push(id);
                step.played(id);
            }
            _ => {}
        }
    }
    // A reply shown before it runs runs once its time is over (issue 637).
    let shown: Vec<u32> = (step.state.talk.conversations.iter())
        .filter(|c| c.chosen.is_some_and(|chosen| now >= chosen.until_ms))
        .map(|c| c.id)
        .collect();
    for id in shown {
        step.run_chosen(id);
    }
    let ready: Vec<(u32, u32)> = step
        .state
        .talk
        .pending_entry
        .iter()
        .filter(|(id, _)| {
            step.state
                .talk
                .index(**id)
                .is_some_and(|at| !step.state.talk.conversations[at].on_hold())
        })
        .map(|(&id, &entry)| (id, entry))
        .collect();
    for (id, entry) in ready {
        step.state.talk.pending_entry.remove(&id);
        step.show(id, entry);
    }
    let due: Vec<u32> = step
        .state
        .talk
        .conversations
        .iter()
        // A line lasts a step at least: what its script queued (a pause
        // while someone walks up) acts first.
        .filter(|c| !c.on_hold() && c.until_ms != u64::MAX && now >= c.until_ms && now > c.shown_ms)
        .map(|c| c.id)
        .collect();
    for id in due {
        step.played(id);
    }
    // Someone gone ends theirs, cut short: its owner or its listener (R12),
    // not the host's character as the PC of a guest's own; one player alone,
    // its owner or its PC, as ever. One made this step is not gone: it is
    // in the world from the step's end (TSL's prologue switches the player
    // to T3-M4, made for it, while its opening conversation plays). Nor is
    // a party member knocked out: it gets up again (`Thing::dead_for_good`;
    // Atton, poisoned in Peragus' hangar bay, falls as his escape's scene
    // begins). An owner dead but not taken away talks on: its conversation
    // is the object's, which stays (TSL's Visquis, killed by his own
    // conversation's script as Mira watches the monitor, `a_305end_setup0`,
    // and the scene goes on) [verify in the exe].
    let made: Vec<ObjectId> = step.out.made.iter().map(|made| made.id).collect();
    let gone: Vec<u32> = step
        .state
        .talk
        .conversations
        .iter()
        .filter(|c| {
            let them = if view.together() {
                [c.owner, c.listener]
            } else {
                [c.owner, c.pc]
            };
            them.iter().any(|id| match view.thing(*id) {
                Some(_) if *id == c.owner && c.owner != c.listener && c.owner != c.pc => false,
                Some(thing) => thing.dead_for_good(),
                None => !made.contains(id),
            })
        })
        .map(|c| c.id)
        .collect();
    for id in gone {
        step.end(id, true);
    }
    // What waits on someone asks again (R4, R12).
    let waiting: Vec<u32> = step
        .state
        .talk
        .conversations
        .iter()
        .filter(|c| c.waits_for != ObjectId::INVALID)
        .map(|c| c.id)
        .collect();
    for id in waiting {
        step.waited(id);
    }
    step.hold_hostiles();
    step.state.talk.barks.retain(|bark| bark.until_ms > now);
    step.leaving_module();
}

impl Step<'_> {
    /// While a player talks, every creature of the area hostile to it does
    /// nothing: each step its queue is cleared and its attacks with it, as
    /// K1's and TSL's `UpdateDialog` clear every frame the actions of each
    /// creature out of the party whose reputation with the player is
    /// hostile (`ClearAllPlayerHostileActions`, `ClearAllActions(TRUE)`),
    /// whatever the conversation and whoever is in it. Its combat state
    /// goes too, queue or none: the attack this step's queue already began
    /// (its intent, its blow not yet swung) and the fight its mind keeps
    /// going on its own (`Change::Disengage`), so a turret already firing
    /// as the talk begins, or a droid a line turns hostile, stands until
    /// it ends (Taris's Sith base, `tar09_trap_dlg`). A bolt in flight
    /// still lands. One not commandable keeps its own; a script's
    /// `CutsceneAttack` blows are no action. A co-op guest's private
    /// conversation, holding no world, holds no one. A conversation a
    /// script starts with `GetFirstPC()`, the main character, holds the
    /// hostiles even while a companion leads, as Darth Bandon's on Manaan
    /// does (`k_pman_survivex`).
    fn hold_hostiles(&mut self) {
        let view = self.view;
        if !view.held {
            return;
        }
        let mains = view.main_characters(&self.state.party);
        let led = crate::world::lent(&self.state.party).map(|body| ObjectId(body.0));
        let Some(speaker_faction) = (self.state.talk.conversations.iter())
            .map(|c| c.pc)
            .find(|pc| mains.contains(pc) || led == Some(*pc))
            .and_then(|pc| self.out.faction(view, pc))
        else {
            return;
        };
        let repute = view.module.repute.with(&self.state.reputation);
        let party: Vec<u32> = self.state.party.creatures().collect();
        // A line that turns a creature hostile holds it in the same step
        // (`Out::faction`), before its first blow.
        let hostiles: Vec<ObjectId> = (view.things.iter())
            .filter(|thing| !mains.contains(&thing.id) && !party.contains(&thing.id.0))
            .filter(|thing| !self.state.uncommandable.contains(&thing.id.0))
            .filter(|thing| {
                self.out.faction(view, thing.id).is_some_and(|faction| {
                    let side = |id: ObjectId, faction, party| crate::module::Side {
                        id: id.0,
                        faction,
                        party,
                    };
                    let is_enemy = repute.hostile(faction, speaker_faction);
                    let is_against = |main: &ObjectId| {
                        let own = side(*main, speaker_faction, true);
                        repute.are_enemies(side(thing.id, faction, false), own, is_enemy)
                    };
                    mains.is_empty() && is_enemy || mains.iter().any(is_against)
                })
            })
            .map(|thing| thing.id)
            .collect();
        let host = view.host(&self.state.party);
        for who in hostiles {
            if self.state.actions.contains_key(&who.0) {
                self.state.clear_queue(who, host);
                self.out.changes.push(crate::script::Change::Clear { who });
            }
            if self
                .out
                .intents
                .get(&who.0)
                .is_some_and(|intent| !intent.passive)
            {
                self.out.intents.remove(&who.0);
            }
            (self.state.strikes)
                .retain(|strike| strike.by != who || strike.began || !strike.assured);
            self.out
                .changes
                .push(crate::script::Change::Disengage { who });
        }
    }
}

/// Who uses `dialog` when a script starts it with `named` and `asker` is who
/// asked (`View::speakers`): `named` itself, where no one asked, it is a
/// seat's body and `dialog` runs on a computer's screen. Taris's strongbox
/// starts its password screen half a second after its own conversation ends,
/// naming `GetLastUsedBy()` (`k_ptar_boxconv`). For a guest's companion
/// `speakers` names the host's character as the PC, so without this the
/// screen opened for the host alone.
fn named_user(
    (library, view): (&crate::script::Library, &View),
    dialog: &str,
    named: ObjectId,
    asker: ObjectId,
) -> ObjectId {
    let computer = || library.dialogue(dialog).is_some_and(is_computer);
    if asker == ObjectId::INVALID && view.seat_of(named).is_some() && computer() {
        named
    } else {
        asker
    }
}

impl Engine<'_> {
    /// The conversation routines (`docs/DIALOGUE.md`).
    pub(in crate::script) fn talk(
        &mut self,
        bound: Bound,
        caller: ObjectId,
        args: &[Value],
    ) -> Value {
        use Bound::*;
        let view = self.view;
        match bound {
            // Refused while a conversation holds the world, as both games'
            // executables refuse it (their dialog state set), its own
            // nodes' scripts too: a locked door's line as a scene walks
            // someone into it is never said. A trigger's call that a guest's
            // body set off is queued, and waits for the scene to end
            // (`View::guest_call`).
            ActionStartConversation => {
                let after_talk = super::running(&self.state.talk, &self.event);
                if self.state.talk.holds_world(&view.seat_bodies())
                    && !view.guest_call(self.event.cue)
                    && after_talk.is_none()
                {
                    return Value::Int(0);
                }
                // TSL's routine takes a fifteenth argument,
                // `bDontClearAllActions`. Unless it is TRUE, TSL's executable
                // clears the caller's actions as `ClearAllActions` does, at
                // the call and before it queues the conversation. A walk, a
                // jump or a wait the script queued on the caller just before
                // is dropped, and the conversation begins at once. K1's
                // routine takes eleven arguments and clears nothing here.
                if args.len() > 14 && int(args, 14) == 0 {
                    self.clear_all(caller);
                }
                let with = object(args, 0);
                self.queue(
                    caller,
                    Action::Converse {
                        with,
                        dialog: crate::script::resref(text(args, 1)),
                        asker: self.event.asker,
                        cue: self.event.cue,
                        after_talk,
                    },
                )
            }
            // Refused while a conversation holds the world, as
            // `ActionStartConversation` is (both games' executables; TSL's
            // lets the dialog action's own `OnDialog` run begin it [verify
            // K1], here none: no click starts one while a scene holds).
            BeginConversation if self.state.talk.holds_world(&view.seat_bodies()) => {
                if let Some(dialog) = view.dialog_or_own(text(args, 0), caller) {
                    self.report.talk.push(Line::Refused {
                        ms: view.now_ms,
                        dialog,
                        why: "already talking",
                    });
                }
                truth(false)
            }
            // Refused while a conversation ends, in the end scripts it runs
            // (`Runner::end`). TSL's executable begins a conversation from a
            // script only when the script answers a request to talk (the
            // owner's `OnDialog` after a click or `ActionStartConversation`),
            // or when no conversation is on screen. The end scripts run
            // before the screen closes. TSLRCM gives the Handmaiden's sisters
            // at the Telos academy and the HK-50s in the HK factory
            // `k_def_dialogue01` as their end-of-conversation script, and its
            // `k_ai_master` dialogue branch calls `BeginConversation()`. With
            // a last speaker to talk to, their conversation began again
            // after every ending.
            BeginConversation if self.state.talk.ending.is_some() => {
                if let Some(dialog) = view.dialog_or_own(text(args, 0), caller) {
                    self.report.talk.push(Line::Refused {
                        ms: view.now_ms,
                        dialog,
                        why: "a conversation is ending",
                    });
                }
                truth(false)
            }
            // With no object named, the conversation is with the caller's
            // last speaker (`GetLastSpeaker`): whoever clicked it or spoke
            // the line its dialogue script heard; else with whoever set off
            // the script (a pazaak player, by the match's end script). One
            // that nobody has spoken to has no one to talk to, and nothing
            // begins. TSL's restored Handmaiden fight (TSLRCM) gives two of
            // the sisters `k_def_dialogue01` as their end-of-conversation
            // script. Its `k_ai_master` dialogue branch calls
            // `BeginConversation()` as the sisters' conversation ends. When
            // the first PC stood in for the missing speaker, the sisters'
            // own conversation began again after every ending, for ever.
            BeginConversation => {
                let dialog = view.dialog_or_own(text(args, 0), caller);
                let Some(dialog) = dialog else {
                    return truth(false);
                };
                let speaker = self
                    .state
                    .last
                    .get(&(caller.0, last::SPEAKER))
                    .map(|id| ObjectId(*id));
                let Some(named) = Some(object(args, 1))
                    .filter(|id| *id != ObjectId::INVALID)
                    .or(speaker)
                    .or(self.event.asker)
                else {
                    self.report.talk.push(Line::Refused {
                        ms: view.now_ms,
                        dialog,
                        why: "no one spoke to its owner",
                    });
                    return truth(false);
                };
                let (pc, asker) = view.speakers(&self.state.party, named, self.event.asker);
                let asker = named_user((self.library, view), &dialog, named, asker);
                self.state.talk.asked.push(Start {
                    owner: caller,
                    pc,
                    asker,
                    partner: ObjectId::INVALID,
                    dialog,
                    bark: false,
                    cue: self.event.cue,
                    after_talk: None,
                });
                truth(true)
            }
            SpeakOneLinerConversation => {
                let dialog = view.dialog_or_own(text(args, 0), caller);
                if let Some(dialog) = dialog {
                    self.state.talk.asked.push(Start {
                        owner: caller,
                        pc: view.first_main_character(&self.state.party),
                        asker: ObjectId::INVALID,
                        partner: ObjectId::INVALID,
                        dialog,
                        bark: true,
                        cue: None,
                        after_talk: None,
                    });
                }
                Value::Int(0)
            }
            // Dropped while a conversation holds the world, as both games'
            // executables drop it (their dialog state set).
            BarkString => {
                if let Ok(strref) = u32::try_from(int(args, 1))
                    && !self.state.talk.holds_world(&view.seat_bodies())
                {
                    bark(
                        self.library,
                        self.state,
                        self.report,
                        view.now_ms,
                        (object(args, 0), strref),
                        self.book,
                    );
                }
                Value::Int(0)
            }
            GetIsInConversation => {
                let host = view.host(&self.state.party);
                truth(self.state.talk.with(object(args, 0), host).is_some())
            }
            GetIsConversationActive => truth(!self.state.talk.conversations.is_empty()),
            GetPCSpeaker => {
                let (talk, host) = (&self.state.talk, view.host(&self.state.party));
                let pc = talk
                    .running
                    .or_else(|| talk.with(caller, host).map(|c| c.pc));
                Value::Object(pc.unwrap_or_else(|| view.first_main_character(&self.state.party)))
            }
            // A cut to a placed camera now, for the conversation whose script
            // runs it (`running`), else the one the caller is in, else
            // the first under way (scenes run it from objects that take no
            // part: the Endar Spire's explosions); outside a conversation it
            // does nothing.
            SetDialogPlaceableCamera => {
                let any = (!self.state.talk.conversations.is_empty()).then_some(0);
                if let Some(at) = self.acted_on(caller).or(any) {
                    self.state.talk.conversations[at].camera = int(args, 0);
                }
                Value::Int(0)
            }
            // An object put on (true) or taken off the persistent dialog
            // orientation/head lock lists (mirrored onto all active
            // conversations so they take effect immediately and across calls).
            SetLockOrientationInDialog | SetLockHeadFollowInDialog => {
                let (who, on) = (object(args, 0), int(args, 1) != 0);
                if who != ObjectId::INVALID {
                    let state_list = if bound == SetLockOrientationInDialog {
                        &mut self.state.lock_turn
                    } else {
                        &mut self.state.lock_head
                    };
                    if on {
                        state_list.insert(who.0);
                    } else {
                        state_list.remove(&who.0);
                    }
                    for c in &mut self.state.talk.conversations {
                        let list = if bound == SetLockOrientationInDialog {
                            &mut c.lock_turn
                        } else {
                            &mut c.lock_head
                        };
                        list.retain(|id| *id != who);
                        if on {
                            list.push(who);
                        }
                    }
                }
                Value::Int(0)
            }
            // The pause holds the conversation at once; the resume waits its
            // turn behind the caller's actions (S5), so a pause, some acting
            // and a resume hold the line through the acting. The pause keeps
            // a place in the queue, but a clear leaves it on
            // (`Engine::clear_queue`).
            ActionPauseConversation => {
                let talk = running(&self.state.talk, &self.event);
                let host = view.host(&self.state.party);
                if let Some(at) = self.state.talk.held_by(caller, talk, host) {
                    self.state.talk.conversations[at].paused = true;
                }
                self.queue(caller, Action::Pause { talk })
            }
            ActionResumeConversation => {
                let talk = running(&self.state.talk, &self.event);
                self.queue(caller, Action::Hold { talk })
            }
            SetCustomToken => {
                let (number, value) = (int(args, 0), text(args, 1).to_string());
                self.report.talk.push(Line::Token {
                    ms: self.view.now_ms,
                    number,
                    value: value.clone(),
                });
                self.state.talk.tokens.insert(number, value);
                Value::Int(0)
            }
            GetScriptParameter => {
                let n = int(args, 0)
                    .checked_sub(1)
                    .and_then(|n| usize::try_from(n).ok());
                let params = self.event.params.as_ref();
                Value::Int(n.and_then(|n| params?.ints.get(n).copied()).unwrap_or(0))
            }
            GetScriptStringParameter => crate::script::engine::string(
                self.event.params.as_ref().map_or_else(String::new, |p| {
                    p.string.iter().map(|&b| char::from(b)).collect()
                }),
            ),
            _ => unreachable!("not a conversation routine: {bound:?}"),
        }
    }

    /// The conversation a routine run by `caller` acts on: the one whose
    /// script runs it (`running`), else the one `caller` takes part in.
    pub(super) fn acted_on(&self, caller: ObjectId) -> Option<usize> {
        let (talk, host) = (&self.state.talk, self.view.host(&self.state.party));
        running(talk, &self.event)
            .and_then(|id| talk.index(id))
            .or_else(|| {
                talk.conversations
                    .iter()
                    .position(|c| c.takes_part(caller, host))
            })
    }
}

impl Step<'_> {
    /// `Action::Hold` at the front of `who`'s queue: the conversation whose
    /// script queued it (`talk`) goes on, where `who` takes part in it or is
    /// its PC (a guest's line resuming `GetPCSpeaker`'s); else the one `who`
    /// takes part in.
    pub(in crate::script) fn resume(&mut self, who: ObjectId, talk: Option<u32>) {
        let host = self.host();
        if let Some(at) = self.state.talk.held_by(who, talk, host) {
            self.state.talk.conversations[at].paused = false;
        }
    }

    /// `Action::Converse` at the front of `who`'s queue: ask to start a
    /// conversation, its owner the other party when a player asks, the asker
    /// when it asks a player, else the one conversed with (the exe's dialog
    /// event), its DLG the one named or the owner's.
    /// With none named, a non-player conversed with that has a DLG of its
    /// own owns it with that DLG, as nwscript.nss says starting one "will
    /// cause their OnDialog event to fire": the one conversed with speaks
    /// (an invisible placeable a scene speaks through: Taris's raid, the
    /// swoop pits' Brejik). reone keeps the asker's DLG [verify in the
    /// game]. A companion in the party is not such a one: the script
    /// passes it as the one conversed with, and the asker's DLG plays
    /// (the Endar Spire's room-3 door opened by Trask).
    /// When neither side is a player, the side that is not the owner is its
    /// other party (`Start::partner`), if that side is a creature.
    pub(in crate::script) fn converse(
        &mut self,
        who: ObjectId,
        with: ObjectId,
        dialog: &str,
        (asker, cue, after_talk): (Option<ObjectId>, Option<crate::script::Cue>, Option<u32>),
    ) {
        let view = self.view;
        // The players' side: their characters, and the body each seat acts
        // through, the companion the host leads (as the party table has it
        // now, `View::host`) or a guest drives
        // (`GetPartyMemberByIndex(0)`: a console's `a_compdlg` talks to it
        // with the console's own dialog, TSL's 3C-FD at the Ebon Hawk's
        // security console; the Endar Spire's `k_pend_comp07` talks to
        // `GetLastUsedBy()`, whoever used it).
        let characters = view.main_characters(&self.state.party);
        let mut pcs = characters.clone();
        pcs.extend(self.host());
        let guests = (view.seats.iter()).filter(|(seat, _)| *seat != crate::world::LEADER_SEAT.0);
        pcs.extend(guests.map(|&(_, body)| body));
        let companion = self.state.party.creatures().any(|body| body == with.0);
        let first = view.first_main_character(&self.state.party);
        // The other party when no player takes part (`Conversation::partner`),
        // if it is a creature the camera can film.
        let partner = |other: ObjectId| match view.thing(other) {
            Some(thing) if thing.creature() => other,
            _ => ObjectId::INVALID,
        };
        // A companion a guest drives asking a player's character (K1's
        // `k_trg_partyinit`: Carth's `ActionStartConversation(GetFirstPC())`)
        // owns it and says its own lines, as one no seat drives does.
        let (owner, pc, partner) = if characters.contains(&with) && !characters.contains(&who) {
            (who, with, ObjectId::INVALID)
        } else if pcs.contains(&who) && with != ObjectId::INVALID {
            (with, who, ObjectId::INVALID)
        } else if pcs.contains(&with) {
            (who, with, ObjectId::INVALID)
        } else if with != ObjectId::INVALID && !companion && view.thing(with).is_some() {
            // TSL's `AIActionDialogObject` signals the dialog event to the
            // one conversed with, the conversation's name with it, and its
            // `OnDialog` begins it: the owner is that one, whoever asked (a
            // scene's `a_start_miraend` runs for Visquis, naming Mira, who
            // says the lines with no `Speaker`), and the other party is the
            // one who asked (Nar Shaddaa's `ref_mira`: Mira asks the
            // refugee, who says its first line to her).
            (with, first, partner(who))
        } else if companion {
            // In TSL's `BeginConversation`, run by a creature in the party,
            // the one who asked starts the conversation with that creature.
            // So a companion that was asked is the other party.
            (who, first, partner(with))
        } else {
            (who, first, ObjectId::INVALID)
        };
        let through =
            (dialog.is_empty() && with != ObjectId::INVALID && !pcs.contains(&with) && !companion)
                .then(|| view.conversation(with).map(str::to_string))
                .flatten();
        let (owner, dialog) = match through {
            Some(dialog) => (with, Some(dialog)),
            None => (
                owner,
                view.dialog_or_own(dialog, owner)
                    .or_else(|| view.conversation(who).map(str::to_string)),
            ),
        };
        let named = pc;
        let (pc, asker) = view.speakers(&self.state.party, pc, asker);
        if let Some(dialog) = dialog {
            let asker = named_user((self.library, view), &dialog, named, asker);
            self.state.talk.asked.push(Start {
                owner,
                pc,
                asker,
                partner,
                dialog,
                bark: false,
                cue,
                after_talk,
            });
        }
    }
}
