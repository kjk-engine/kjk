//! A line shown: its replies offered, its speaker and listener, their
//! turns, gestures and fades, the story's progress.

use super::*;

/// Whether entry link `link` of `dlg` leads to a reply that is always
/// offered and has words. The link has no condition, so `Step::holds`
/// always takes it, and the reply's text is more than developer notes
/// (`says_nothing`).
fn always_worded(library: &crate::script::Library, dlg: &Dlg, link: &Link) -> bool {
    link.active.script.is_empty()
        && link.active2.script.is_empty()
        && (dlg.replies.get(link.index as usize)).is_some_and(|reply| !says_nothing(library, reply))
}

impl Step<'_> {
    /// The replies an entry offers now, in order.
    pub(super) fn offer(
        &mut self,
        dlg: &Dlg,
        id: u32,
        entry: u32,
        owner: ObjectId,
        pc: ObjectId,
    ) -> Vec<u32> {
        let Some(node) = dlg.entries.get(entry as usize) else {
            return Vec::new();
        };
        node.links
            .iter()
            .filter(|link| (link.index as usize) < dlg.replies.len())
            .filter(|link| self.holds(link, id, owner, pc))
            .map(|link| link.index)
            .collect()
    }

    /// The first object tagged `tag` (`script::tagged`).
    pub(super) fn first_tagged(&self, tag: &str) -> Option<ObjectId> {
        crate::script::tagged(self.view, self.out, tag)
            .next()
            .map(|tagged| tagged.id)
    }

    /// Who says a node: `speaker_for`, else the owner (a line held for an
    /// interjection whose speaker left meanwhile; a link is never taken to
    /// a line whose speaker is not here, `speaker_here`).
    pub(super) fn speaker(&self, tag: &str, owner: ObjectId) -> ObjectId {
        self.speaker_for(tag, owner).unwrap_or(owner)
    }

    /// Who a node's `Speaker` names, as both executables find it: none
    /// named, the owner; the owner's own tag, the owner; else the object
    /// tagged so nearest the owner within `dialogue::speakers::REACH_M`,
    /// taken in the area's order as their search keeps its best (Q-0323:
    /// the first match's plain distance becomes the bar the later ones'
    /// squared distances must meet). One `SetForceAlwaysUpdate` flagged is
    /// taken however far, its distance then the bar (TSL's
    /// `GetNearestObjectByName` lets an object with that flag past the
    /// radius: Dhagon's call to the throne room). None when no one answers
    /// (a companion not in the party). `OWNER` and `PLAYER` are no keywords here. An
    /// owner without a place (none in the area) takes the first tagged
    /// [verify: the executables find none from an owner out of an area].
    pub(super) fn speaker_for(&self, tag: &str, owner: ObjectId) -> Option<ObjectId> {
        if tag.is_empty() {
            return Some(owner);
        }
        let Some(home) = self.view.thing(owner) else {
            return self.first_tagged(tag);
        };
        if home.tag() == key(tag) {
            return Some(owner);
        }
        let origin = home.position;
        let reach = self.book.dialogue.speakers.reach_m;
        let mut bar = reach * reach;
        let mut found = None;
        for tagged in crate::script::tagged(self.view, self.out, tag) {
            let squared: f32 = (0..3)
                .map(|axis| {
                    let d = tagged.at[axis] - origin[axis];
                    d * d
                })
                .sum();
            if squared <= bar || self.state.always_update.contains(&tagged.id.0) {
                bar = squared.sqrt();
                found = Some(tagged.id);
            }
        }
        found
    }

    /// Whether a link to `entry` may be taken for its speaker: the one its
    /// `Speaker` names is here (`speaker_for`). Both executables test it
    /// before the link's condition, which a line passed over never runs.
    pub(super) fn speaker_here(&self, dlg: &Dlg, entry: u32, owner: ObjectId) -> bool {
        dlg.entries
            .get(entry as usize)
            .is_some_and(|node| self.speaker_for(&node.speaker, owner).is_some())
    }

    /// Shows `entry`, times the line and runs its scripts; its replies are
    /// chosen once the line has played (`offer_replies`).
    pub(super) fn show(&mut self, id: u32, entry: u32) {
        let now = self.view.now_ms;
        let library = self.library;
        let Some(c) = self.state.talk.conversations.iter().find(|c| c.id == id) else {
            return;
        };
        let (owner, pc, dialog) = (c.owner, c.pc, c.dialog.clone());
        let player = self.player(c);
        let Some(dlg) = library.dialogue(&dialog) else {
            return;
        };
        let Some(node) = dlg.entries.get(entry as usize) else {
            return;
        };
        let speaker = self.speaker(&node.speaker, owner);
        if !self.interjection(id, speaker) {
            // Held, the line it waits to say kept.
            if let Some(at) = self.state.talk.index(id) {
                let c = &mut self.state.talk.conversations[at];
                (c.entry, c.speaker) = (entry, speaker);
                c.replies.clear();
                c.marks.clear();
            }
            return;
        }
        // The end script of an interjector's conversation cut short may
        // have ended this one.
        let Some(at) = self.state.talk.index(id) else {
            return;
        };
        let alien = library.alien_voice(dlg, node).is_some();
        let variant = self.state.talk.conversations[at].entry_variant(entry, alien);
        let voice = library.entry_voice(dlg, node, variant);
        let voiced = alien || !node.sound.is_empty() || !node.vo.is_empty();
        // A line that begins its camera model's clip films it from now; one
        // carrying it on, from where the clip began (`camera_cue`). A line
        // that begins the clip the camera is still playing carries it on
        // too: the camera model goes on with the clip it plays, so lines
        // that each start the same clip make one flight (TSLRCM's
        // `enc_ruin`, whose Kreia lines each start `cut001w`).
        let cue = crate::script::camera_cue(node.camera_animation);
        let clip_from = {
            let c = &self.state.talk.conversations[at];
            let from = c.clip_from_ms;
            let playing = from != 0
                && dlg
                    .entries
                    .get(c.entry as usize)
                    .and_then(|shown| {
                        let (name, _) = crate::script::camera_cue(shown.camera_animation)?;
                        let ms = library.camera_clip(&dlg.camera_model, shown.camera_animation)?;
                        (now < from + u64::from(ms)).then_some(name)
                    })
                    .is_some_and(|name| cue.as_ref().is_some_and(|(cued, _)| *cued == name));
            match cue {
                Some((_, true)) if from != 0 => from,
                Some(_) if playing => from,
                Some(_) => now,
                None => from,
            }
        };
        // A line that waits on its camera model's clip lasts its own timer
        // (`line_ms`) raised to what is left of the clip, as the K1 and TSL
        // executables end a line once its timer and every wait its flags
        // name are done.
        let clip = (node.wait_flags & WAIT_ANIMATION != 0)
            .then(|| library.camera_clip(&dlg.camera_model, node.camera_animation))
            .flatten()
            .map(|ms| (clip_from + u64::from(ms)).saturating_sub(now));
        let gestures = self.gestures(dlg, node, (owner, player));
        // The looping gestures of the entry shown before end, unless this
        // one plays them again (`held_gestures`).
        let before = self.held_gestures(at, (owner, player));
        // Its first line, in a conversation a player started by using its
        // owner (`Conversation::asker`), not one a script started.
        let clicked = {
            let c = &self.state.talk.conversations[at];
            c.before_first_entry() && c.asker != ObjectId::INVALID
        };
        // One waiting on its gestures lasts the longest of their clips,
        // played once (none where the model has no length for its clip
        // [verify]); stunt clips are not measured.
        let gestured = (node.wait_flags & WAIT_ANIMS != 0)
            .then(|| {
                let played = |&(who, animation): &(ObjectId, u16)| {
                    library.clip_ms(self.view.appearance(who)?, animation)
                };
                gestures.iter().filter_map(played).max()
            })
            .flatten();
        // A line on a computer screen (`ConversationType` 1) can show its
        // replies at once. That happens when the line has no delay, no
        // voice, no wait flag and no placed camera, and when at least one of
        // its worded replies has no condition. Such a reply is always
        // offered, so the line stays on screen until the player picks.
        // Without this, an unvoiced prompt with a long text waits out its
        // whole reading time with no replies shown (the bounty boards and
        // the Yavin shuttle in Echoes of the Republic). A line whose worded
        // replies all have conditions keeps its reading time. Those
        // conditions run only after the line has played, and they may leave
        // just a silent reply, which is taken at once. A line with only a
        // silent reply, such as "[Searching...]", keeps its reading time too.
        let at_once = is_computer(dlg)
            && node.delay.is_none()
            && !voiced
            && node.wait_flags == 0
            && node.camera_angle != PLACED_CAMERA
            && (node.links.iter()).any(|link| always_worded(library, dlg, link));
        let timed = if at_once {
            self.book.dialogue.lines.least_line_ms
        } else {
            line_ms_with_rules(
                library,
                node,
                (voice.as_ref().map(|(_, ms)| *ms), voiced),
                (dlg.animated_cut, clip.is_some()),
                self.book,
            )
        };
        let length = timed
            .max(clip.unwrap_or(0))
            .max(gestured.map_or(0, u64::from));
        {
            let c = &mut self.state.talk.conversations[at];
            c.entry = entry;
            c.speaker = speaker;
            c.replies.clear();
            c.shown_ms = now;
            c.clip_from_ms = clip_from;
            c.until_ms = now + length;
            c.auto = false;
            c.marks.clear();
            if is_computer(dlg) {
                c.asking = ObjectId::INVALID;
            }
            c.camera = 0;
            c.waits_for = ObjectId::INVALID;
            c.locked |= story_line(library, dlg, entry);
            c.angle = c.entry_angle(entry, node);
        }
        // Whoever stands at a computer counts as its asker, clicked or not.
        if clicked && !is_computer(dlg) {
            self.face_asker(at);
        }
        let listener = self.listener_for(node, speaker, &self.state.talk.conversations[at], player);
        self.says(at, speaker, listener);
        self.line(Line::Entry {
            ms: now,
            id,
            dialog: dialog.clone(),
            entry,
            speaker,
            voice: voice.map(|(name, _)| name.to_string()),
        });
        self.progress(node);
        self.node_fade(&node.fade);
        // A player who starts a conversation by clicking a body stands it
        // up from a loop it sits or meditates in (a seated companion on the
        // Ebon Hawk), unless its first line lists it with a gesture. A scene
        // that a script starts leaves its bodies in the loops its scripts
        // played, such as Atton at the helm and the crew at their posts.
        if clicked
            && !dlg.animated_cut
            && !dlg.staged()
            && !gestures.iter().any(|&(who, _)| who == owner)
        {
            self.out
                .changes
                .push(crate::script::Change::ResetDialogPose {
                    who: owner,
                    keep_posture: false,
                });
        }
        // A lying or sitting gesture lasts through the lines that leave its
        // body out (`combat::gesture::posture`). The party knocked out on
        // Telos (`261exit`) and the player shocked in Visquis's ambush on
        // Nar Shaddaa (`visquis`) stay down while others speak.
        for (who, animation) in before {
            if !crate::combat::gesture::posture(animation) && !gestures.contains(&(who, animation))
            {
                self.out
                    .changes
                    .push(crate::script::Change::StopAnimating { who, animation });
            }
        }
        // A looping gesture loops for as long as its entry is shown, a
        // paused conversation's wait included, and goes on unbroken into
        // the next entry that plays it too. Brotherhood of Shadow's last
        // scene on the Orion lays the player and Daemon Drexl down with
        // `ANIMATION_LOOPING_DEAD` on every entry, and its scripts pause the
        // conversation between the lines. Any other gesture plays for the
        // line's length. When a gesture ends, its body plays what it went
        // over again (`combat::gesture`).
        for (who, animation) in gestures {
            let ms = match looping(animation) {
                true => u32::MAX,
                false => u32::try_from(length).unwrap_or(u32::MAX),
            };
            self.out.changes.push(crate::script::Change::Gesture {
                who,
                play: (animation, ms),
                talk: id,
            });
        }
        for call in [&node.script, &node.script2] {
            self.call_action(call, id, owner, pc);
        }
    }

    /// The replies of the line conversation `id` shows, chosen now it has
    /// played: TSL's `CSWSDialog::SendDialogEntry` sets the line's delay,
    /// runs its Script and Script2, then `CSWSObject::SendDialogReplies`,
    /// which waits while `IsDialogDelay` holds before
    /// `CSWSDialog::SendDialogReplies` checks each reply's conditions; so
    /// what the line's scripts set, and what was done while it played, is
    /// what they read (Ralon's E37, `a_ralo_dialogue`, sets the local his
    /// [Awareness] reply checks) [verify in K1's exe]. One silent reply is
    /// taken at once (`Conversation::auto`); others are offered.
    pub(super) fn offer_replies(&mut self, id: u32) {
        let library = self.library;
        let Some(c) = self.state.talk.conversations.iter().find(|c| c.id == id) else {
            return;
        };
        let (entry, owner, pc, dialog) = (c.entry, c.owner, c.pc, c.dialog.clone());
        let Some(dlg) = library.dialogue(&dialog) else {
            return;
        };
        let replies = self.offer(dlg, id, entry, owner, pc);
        let auto = replies.len() == 1 && says_nothing(library, &dlg.replies[replies[0] as usize]);
        let Some(at) = self.state.talk.index(id) else {
            return;
        };
        let c = &mut self.state.talk.conversations[at];
        c.replies = replies.clone();
        c.auto = auto;
        if !replies.is_empty() {
            c.offer_angles(dlg, &replies);
        }
        if !auto && !replies.is_empty() {
            self.line(Line::Offered {
                ms: self.view.now_ms,
                id,
                dialog,
                replies,
            });
        }
    }

    /// A line's `AnimList`, but for `dlg`'s stunt participants, whose
    /// stunt models the views pose: each participant (`owner`, `player` as
    /// `Step::player` has it, else by tag; one not found is left out, as
    /// reone does) and its animation (`Library::dialog_animation`: a
    /// `dialoganimations.2da` row's, or a cutscene clip on its own body:
    /// TSL's player afloat in `101awake`'s kolto tank), which it plays for
    /// the line's length, as `PlayAnimation` would.
    pub(super) fn gestures(
        &self,
        dlg: &Dlg,
        node: &Node,
        (owner, player): (ObjectId, ObjectId),
    ) -> Vec<(ObjectId, u16)> {
        let library = self.library;
        let stunt = |tag: &str| {
            dlg.stunts
                .iter()
                .any(|(of, _)| fmt_odyssey::dlg::same_participant(of, tag))
        };
        node.anims
            .iter()
            .filter(|(tag, _)| !stunt(tag))
            .filter_map(|(tag, value)| {
                let animation = library.dialog_animation(*value)?;
                let who = participant(tag, (owner, player), |tag| self.first_tagged(tag))?;
                Some((who, animation))
            })
            .collect()
    }

    /// The looping gestures (`looping`) of the entry conversation `at`
    /// shows, which hold until the next entry or the conversation's end:
    /// none before its first entry is shown.
    pub(super) fn held_gestures(
        &self,
        at: usize,
        (owner, player): (ObjectId, ObjectId),
    ) -> Vec<(ObjectId, u16)> {
        let c = &self.state.talk.conversations[at];
        if c.shown_ms == 0 {
            return Vec::new();
        }
        let Some(dlg) = self.library.dialogue(&c.dialog) else {
            return Vec::new();
        };
        let Some(node) = dlg.entries.get(c.entry as usize) else {
            return Vec::new();
        };
        let mut held = self.gestures(dlg, node, (owner, player));
        held.retain(|&(_, animation)| looping(animation));
        held
    }

    /// What the last node left of its fade goes as the next one plays, at
    /// once and whichever kind it is, as both executables' clients reset the
    /// dialog's fade between an entry and its replies: an empty reply's
    /// cover (`NodeFade::COVER`) lasts until the line after it.
    fn clear_node_fade(&mut self) {
        let now = self.view.now_ms;
        if let Some(fade) = self.out.fade(self.view).filter(|fade| fade.conversation) {
            self.out.fade = Some(fade.cleared(now));
        }
    }

    /// A node's own fade as it plays, before its scripts (theirs then
    /// win), the last node's gone (`clear_node_fade`): 3 fades in, holding its colour through its delay (a first
    /// entry's opens a scene from black), 4 fades out, 1 covers at once, 2
    /// uncovers at once; marked as the conversation's, which lifts it as it
    /// ends (`finish`). Any other kind does nothing.
    pub(super) fn node_fade(&mut self, fade: &NodeFade) {
        self.clear_node_fade();
        let (length, out) = match fade.kind {
            NodeFade::COVER => (0.0, true),
            NodeFade::UNCOVER => (0.0, false),
            NodeFade::IN => (fade.length, false),
            NodeFade::OUT => (fade.length, true),
            _ => return,
        };
        let set = self
            .out
            .set_fade(self.view, (fade.delay, length), fade.colour, out);
        set.conversation = true;
        if !out {
            set.from = 1.0;
        }
    }

    /// What a node does to the story as it plays: its quest reaches its
    /// entry (never back: a lower entry than the quest's leaves it), with
    /// the entry's share of the quest's XP; its plot gives its share of
    /// the plot's XP.
    pub(super) fn progress(&mut self, node: &Node) {
        let entry = node.quest_entry as i32;
        if self.state.set_quest(&node.quest, entry, false) {
            self.line(Line::Journal {
                ms: self.view.now_ms,
                quest: key(&node.quest),
                entry,
            });
            self.out.statuses.push(crate::snapshot::StatusKind::Journal);
            let xp = crate::script::xp::mentor_with_rules(
                self.view,
                self.state,
                self.library.quest_xp(&node.quest, entry),
                self.book,
            );
            self.out.story_xp(self.view, self.state, xp);
            crate::script::xp::tell_pc_level(self.library, self.view, self.state);
        }
        if let Some(xp) = self.library.experience().plot(node.plot_index) {
            let share = crate::script::xp::mentor_with_rules(
                self.view,
                self.state,
                (xp as f32 * node.plot_xp) as i32,
                self.book,
            );
            self.out.story_xp(self.view, self.state, share);
            crate::script::xp::tell_pc_level(self.library, self.view, self.state);
        }
    }

    /// Whom `speaker`'s line `node` is said to (S2): the one its `Listener`
    /// names (`participant`); else the previous line's speaker
    /// (`Conversation::pair`); else, at the first line or the speaker
    /// talking twice running, the other party (`Conversation::partner`)
    /// when two non-players converse and it is still there, else `pc`
    /// (`Step::player`). A line held for a
    /// speaker who left meanwhile is said by the owner (`speaker`); its
    /// `Listener` naming that owner then names no one either, so the line
    /// is not said to the one saying it. A line that names its own speaker
    /// as its listener keeps it (ten K1 entries do; the camera films that
    /// pair at one point, `dialog_same_point`).
    pub(super) fn listener_for(
        &self,
        node: &Node,
        speaker: ObjectId,
        c: &Conversation,
        pc: ObjectId,
    ) -> ObjectId {
        let stood_in = self.speaker_for(&node.speaker, c.owner).is_none();
        let named = (!node.listener.is_empty())
            .then(|| participant(&node.listener, (c.owner, pc), |tag| self.first_tagged(tag)))
            .flatten()
            .filter(|&named| !(stood_in && named == speaker));
        let previous = c.pair.0;
        let partner = Some(c.partner).filter(|&partner| self.view.thing(partner).is_some());
        named.unwrap_or(if previous == ObjectId::INVALID || previous == speaker {
            partner.unwrap_or(pc)
        } else {
            previous
        })
    }

    /// `speaker` starts a line to `listener` in the conversation at `at`
    /// (S2): they are its pair, and they turn to each other (`face_pair`).
    pub(super) fn says(&mut self, at: usize, speaker: ObjectId, listener: ObjectId) {
        let c = &mut self.state.talk.conversations[at];
        (c.pair, c.listener_now) = ((speaker, listener), listener);
        self.face_pair(at, speaker, listener);
    }

    /// The owner of the conversation at `at`, which a player started by
    /// using it, turns fully to that player at once, whatever its head arc,
    /// as in the original games. This is the only turn that
    /// `SetOrientOnClick` and the creature file's `NotReorienting` switch
    /// off (`State::turns_on_click`). They do not stop the turns at the
    /// starts of lines (`face_pair`).
    fn face_asker(&mut self, at: usize) {
        let c = &self.state.talk.conversations[at];
        let who = c.owner;
        let kept = (self.view.facts(who)).is_some_and(|facts| facts.not_reorienting);
        if !self.state.turns_on_click(who.0, kept) || !self.may_turn(who, c) {
            return;
        }
        let (Some(from), Some(toward)) = (self.view.thing(who), self.view.thing(c.asker)) else {
            return;
        };
        let yaw = aim(from, toward);
        self.out
            .changes
            .push(crate::script::Change::Face { who, yaw });
    }

    /// At a line's start (S2), outside an `AnimatedCut` DLG and a computer's
    /// screen (`is_computer`): the listener turns to the speaker, then the
    /// speaker to the listener (`turn`), at once.
    pub(super) fn face_pair(&mut self, at: usize, speaker: ObjectId, listener: ObjectId) {
        let c = &self.state.talk.conversations[at];
        let still = self
            .library
            .dialogue(&c.dialog)
            .is_none_or(|dlg| dlg.animated_cut || is_computer(dlg));
        if still {
            return;
        }
        let turns: Vec<crate::script::Change> = [(listener, speaker), (speaker, listener)]
            .into_iter()
            .filter_map(|(who, to)| self.turn(who, to, c))
            .collect();
        self.out.changes.extend(turns);
    }

    /// Whether `who` turns in the conversation `c`: a body that is not on
    /// the lock-orientation list (`lock_turn`) and whose creature file lets
    /// it walk. The originals ask nothing more. A body that lies down
    /// (`Character::lying`) also stays as it lies, which is kjk's own rule:
    /// the Exile on the Ebon Hawk's medbay bed must not swing round when
    /// the player uses the body.
    fn may_turn(&self, who: ObjectId, c: &Conversation) -> bool {
        let Some(thing) = self.view.thing(who).filter(|thing| thing.creature()) else {
            return false;
        };
        let body = self.view.facts(who).and_then(|facts| facts.body);
        !c.lock_turn.contains(&who)
            && !self.state.lock_turn.contains(&who.0)
            && body.is_none_or(|body| body.walk_mps > 0.0)
            && !(thing.character.as_ref()).is_some_and(|character| character.lying)
    }

    /// How `who`, a body, turns to `to` at a line's start (S2), if it
    /// turns (`may_turn`): with a head
    /// arc (its template's `Body::head_arc_h`, a player's by its persona's
    /// appearance, `Library::head_arc`) its head may follow, only by
    /// θ − (arc + 1°) where the angle θ to `to` is past the arc, not at all
    /// within it; fully on the head-follow lock list (`lock_head`), or with
    /// no arc ([verify] a 0 arc read as a head that can't follow).
    pub(super) fn turn(
        &self,
        who: ObjectId,
        to: ObjectId,
        c: &Conversation,
    ) -> Option<crate::script::Change> {
        let (from, toward) = (self.view.thing(who)?, self.view.thing(to)?);
        if who == to || !self.may_turn(who, c) {
            return None;
        }
        let aim = aim(from, toward);
        // A turn made earlier in this step (`face_asker`) is not in the view
        // yet.
        let now = (self.out.changes.iter().rev())
            .find_map(|change| match change {
                crate::script::Change::Face { who: turned, yaw } if *turned == who => Some(*yaw),
                _ => None,
            })
            .unwrap_or(from.yaw);
        let arc = match self.view.facts(who).and_then(|facts| facts.body) {
            Some(body) => body.head_arc_h,
            None => (from.persona.as_ref())
                .map_or(0.0, |persona| self.library.head_arc(persona.appearance)),
        }
        .fmax(0.0);
        let yaw =
            if arc == 0.0 || c.lock_head.contains(&who) || self.state.lock_head.contains(&who.0) {
                aim
            } else {
                let off = (aim - now + 180.0).rem_euclid(360.0) - 180.0;
                if off.abs() <= arc {
                    return None;
                }
                now + off - off.signum() * (arc + self.book.dialogue.cameras.head_margin)
            };
        Some(crate::script::Change::Face { who, yaw })
    }
}

/// The yaw at which `from` faces `toward` (degrees from +X).
fn aim(from: &crate::script::Thing, toward: &crate::script::Thing) -> f32 {
    let (a, b) = (from.position, toward.position);
    crate::math::atan2_deg(b[1] - a[1], b[0] - a[0])
}

/// Whether a gesture's animation loops: a looping `ANIMATION_…` constant (the
/// low range), or an animation by row or cutscene clip that loops
/// (`combat::idle::LOOPED_ROWS` and above).
fn looping(animation: u16) -> bool {
    use crate::combat::idle::{FIRE_AND_FORGET, LOOPED_ROWS};
    !(FIRE_AND_FORGET..LOOPED_ROWS).contains(&animation)
}
