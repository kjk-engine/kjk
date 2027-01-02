//! Experience (I19, `docs/WORLD-STATE.md`). The party's is KOTOR's pool:
//! what one member gains every player and every available companion has
//! (`inventory::PARTY`'s); a creature outside the party keeps its own. Kept
//! in the scripts' state (a save carries it).
//!
//! Scripts give and set it (`GiveXPToCreature`, `SetXP`, `GivePlotXP`).
//! The story gives plot XP (`plot.2da`): a journal entry's share of its
//! quest's as the quest reaches it, a conversation node's share of its
//! plot's as it plays. A death gives the party what the creature's
//! challenge rating is worth at the party's level (`xptable.2da`): the
//! engine's, no script gives it.

use std::collections::BTreeMap;

use crate::math::DetFloat as _;
use script_ncs::vm::{ObjectId, Value};
use sim_core::campaign::Belonging;

use super::engine::{Bound, Engine, int, object, text};
use super::mods::Purse;
use super::state::State;
use super::{Library, Out, View, items};
use crate::combat::balance::Balance;
use crate::inventory::PARTY;
use crate::notice::Notice;
use crate::snapshot::StatusKind;
use crate::wire::Writer;

/// The XP tables: `plot.2da` (label, XP) by row, and `xptable.2da`'s XP a
/// death gives by the party's level (row) and the challenge rating
/// (column `c0`, `c1`, …); TSL's `autobalance.2da` `CRMod` by row, and
/// `npc.2da`'s `PercentXP` of its rows 13 (`GAME_XP_General`) and 14
/// (`PER_NPC_Bonus`), which TSL's executable scales a death's XP by; and
/// `autobalance.2da`'s multipliers by row (`combat::balance`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Experience {
    pub plots: Vec<(String, i32)>,
    pub kills: Vec<Vec<i32>>,
    pub balance_cr: Vec<i32>,
    pub percent: Option<(i32, i32)>,
    pub balance: Vec<Balance>,
}

impl Experience {
    /// Plot row `row`'s XP.
    pub fn plot(&self, row: i32) -> Option<i32> {
        let row = usize::try_from(row).ok()?;
        self.plots.get(row).map(|(_, xp)| *xp)
    }

    /// The plot labelled `label`'s XP (any case).
    pub fn plot_named(&self, label: &str) -> Option<i32> {
        self.plots
            .iter()
            .find(|(of, _)| of.eq_ignore_ascii_case(label))
            .map(|(_, xp)| *xp)
    }

    /// What a death of challenge rating `challenge` gives a party of level
    /// `level`: the rows end at the table's last level, the columns at its
    /// highest rating.
    pub fn kill(&self, level: u8, challenge: f32) -> i32 {
        let row = usize::from(level.max(1) - 1).min(self.kills.len().saturating_sub(1));
        let Some(row) = self.kills.get(row) else {
            return 0;
        };
        let column = (challenge.fmax(0.0) as usize).min(row.len().saturating_sub(1));
        row.get(column).copied().unwrap_or(0)
    }

    /// What a death gives in TSL (`CSWSCreature::ApplyDeathExperience`,
    /// `CalculateDeathExperience`): `xptable.2da` at the row of the level
    /// the PC's XP reaches (`potential`) and the creature's rating (an
    /// autobalanced one's, `autobalanced`: its `CRMod` past the PC's level,
    /// at least 0), both at most 30; times `GAME_XP_General`'s percent and,
    /// `PER_NPC_Bonus` above 0, its share by each party member; rounded up.
    pub fn tsl_kill(
        &self,
        potential: u8,
        challenge: f32,
        autobalanced: Option<(u8, u8)>,
        members: usize,
    ) -> i32 {
        self.tsl_kill_with_rules(
            potential,
            challenge,
            autobalanced,
            members,
            &rules::DEFAULTS,
        )
    }

    /// [`Self::tsl_kill`] reading a live [`rules::RuleBook`].
    pub fn tsl_kill_with_rules(
        &self,
        potential: u8,
        challenge: f32,
        autobalanced: Option<(u8, u8)>,
        members: usize,
        book: &rules::RuleBook,
    ) -> i32 {
        let rating = match autobalanced {
            Some((set, pc_level)) => {
                let crmod = self.balance_cr.get(usize::from(set)).copied().unwrap_or(0);
                (i32::from(pc_level.max(1)) + crmod).max(0)
            }
            None => challenge as i32,
        };
        let tsl_most = book.progression.experience.tsl_most;
        let row = usize::from(potential.max(1) - 1).min(tsl_most);
        let column = usize::try_from(rating).unwrap_or(0).min(tsl_most);
        let base = self
            .kills
            .get(row.min(self.kills.len().saturating_sub(1)))
            .and_then(|row| row.get(column.min(row.len().saturating_sub(1))))
            .copied()
            .unwrap_or(0) as f32;
        let (general, per_npc) = self.percent.unwrap_or((100, 0));
        let mut xp = base * general as f32 / 100.0;
        if per_npc > 0 {
            xp *= per_npc as f32 / 100.0 * members as f32 + 1.0;
        }
        xp.ceil() as i32
    }

    /// Scaling set `set`'s multipliers (`ObjectData::multiplier_set`): none
    /// for set 0 (no scaling) or a row the table lacks.
    pub fn balance(&self, set: u8) -> Option<&Balance> {
        self.balance.get(usize::from(set)).filter(|_| set != 0)
    }

    pub fn balance_rows(&self) -> &[Balance] {
        &self.balance
    }

    pub(crate) fn digest_into(&self, out: &mut Writer) {
        out.u32(self.plots.len() as u32);
        for (label, xp) in &self.plots {
            out.string(label);
            out.u32(*xp as u32);
        }
        out.u32(self.kills.len() as u32);
        for row in &self.kills {
            out.u32(row.len() as u32);
            for xp in row {
                out.u32(*xp as u32);
            }
        }
        // TSL's alone, so K1's digest stays.
        if !self.balance_cr.is_empty() || self.percent.is_some() {
            out.u32(self.balance_cr.len() as u32);
            for crmod in &self.balance_cr {
                out.u32(*crmod as u32);
            }
            let (general, per_npc) = self.percent.unwrap_or((100, 0));
            out.u32(general as u32);
            out.u32(per_npc as u32);
            for set in &self.balance {
                for column in set.columns() {
                    out.u32(column.to_bits());
                }
            }
        }
    }
}

impl Library {
    /// The XP quest `tag` reaching entry `entry` gives: the entry's share
    /// of its quest's plot XP.
    pub fn quest_xp(&self, tag: &str, entry: i32) -> i32 {
        let Some(quest) = self.quests().get(tag) else {
            return 0;
        };
        let share = u32::try_from(entry)
            .ok()
            .and_then(|entry| quest.entry(entry))
            .map_or(0.0, |entry| entry.xp);
        let xp = self.experience().plot(quest.plot).unwrap_or(0);
        (xp as f32 * share) as i32
    }
}

/// Whose XP `who`'s is: the party's for a player, a companion in the
/// party or one available to it; else its own. With experience of their own
/// the players' characters have that of their players (`State::learner`).
pub fn holder(view: &View, state: &State, who: ObjectId) -> u32 {
    let available = state
        .party
        .available
        .values()
        .any(|npc| npc.object == Some(who.0));
    if available || items::shares(view, &state.party, who) {
        state.learner(who.0)
    } else {
        who.0
    }
}

/// A use of a skill that TSL rewards with experience.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillXp {
    /// A mine (or a trapped door or placeable) disarmed or recovered.
    Mine,
    /// A lock opened with Security.
    Lock,
}

impl SkillXp {
    /// What TSL's executable gives the party for this use against `dc`
    /// when the main character is of level `level`
    /// (`CSWSCreature::AIActionDisarmMine`, `AIActionRecoverMine`,
    /// `CSWSObject::AIActionUnlockObject`). The reward is a multiple of the
    /// level. The higher multiple counts when `dc` is at least the level +
    /// `HARD_OVER`.
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn worth(self, level: u8, dc: i16) -> i32 {
        self.worth_with_rules(level, dc, &rules::DEFAULTS)
    }

    /// [`Self::worth`] reading a live [`rules::RuleBook`].
    pub fn worth_with_rules(self, level: u8, dc: i16, book: &rules::RuleBook) -> i32 {
        let skill_xp = &book.progression.skill_xp;
        let [easier, hard] = match self {
            SkillXp::Mine => skill_xp.mine,
            SkillXp::Lock => skill_xp.lock,
        };
        let level = i16::from(level);
        let hard_at = level + skill_xp.hard_over;
        let per_level = if dc >= hard_at { hard } else { easier };
        per_level * i32::from(level)
    }
}

/// [`reward_skill`] reading a live [`rules::RuleBook`].
pub(crate) fn reward_skill_with_rules(
    library: &Library,
    view: &View,
    state: &mut State,
    out: &mut Out,
    (user, used): (ObjectId, SkillXp),
    dc: i16,
    book: &rules::RuleBook,
) {
    use crate::combat::passive::Game;
    if Game::named(&view.module.game) != Game::Tsl {
        return;
    }
    let level = view
        .thing(main_character(view, state, Some(user.0)))
        .and_then(|pc| pc.character)
        .map(|character| character.level);
    let Some(level) = level else {
        return;
    };
    let amount = mentor_with_rules(view, state, used.worth_with_rules(level, dc, book), book);
    out.reward(view, state, Some(user.0), amount);
    tell_pc_level(library, view, state);
}

/// The main character of the one who did something: the own character of the
/// player who plays `by`, when each player has their own experience and it is
/// here, or else the party's first (`View::first_main_character`).
pub(crate) fn main_character(view: &View, state: &State, by: Option<u32>) -> ObjectId {
    let own = by.map(|by| ObjectId(state.learner(by)));
    own.filter(|own| view.thing(*own).is_some())
        .unwrap_or_else(|| view.first_main_character(&state.party))
}

/// Who gets the experience for what `by` did, when it is not the same for all
/// players: every player whose character is here and in the group of the player
/// who has `by`. Without such a player it is everybody here.
fn earners(view: &View, state: &State, by: Option<u32>) -> Vec<Purse> {
    let players = || state.mods.players.values().copied();
    let factions = &state.mods.factions;
    let by = by.and_then(|by| players().find(|player| player.has(by)));
    let group = by.map(|player| factions.group(player.own));
    let is_here = |body: u32| view.thing(ObjectId(body)).is_some();
    players()
        .filter(|player| is_here(player.own) || is_here(player.acts))
        .filter(|player| group.is_none_or(|group| factions.group(player.own) == group))
        .collect()
}

/// `amount` with the first active party member's Mentor bonus added, rounded
/// up (`CSWPartyTable::DistributeExperience`: 3 % up to level 6, 5 % up to
/// 12, 7 % above that).
pub(crate) fn mentor_with_rules(
    view: &View,
    state: &State,
    amount: i32,
    book: &rules::RuleBook,
) -> i32 {
    if amount <= 0 {
        return amount;
    }
    let level = view
        .party
        .iter()
        .copied()
        .chain(state.party.creatures().map(ObjectId))
        .filter_map(|id| view.thing(id)?.character)
        .find(|character| character.worn.knows(crate::combat::sheet::feats::MENTOR))
        .map(|character| character.worn.level)
        .unwrap_or(0);
    if level == 0 {
        return amount;
    }
    mentor_bonus_with_rules(amount, level, book)
}

/// `amount` with the Mentor bonus for `level` added, rounded up.
fn mentor_bonus_with_rules(amount: i32, level: u8, book: &rules::RuleBook) -> i32 {
    if amount <= 0 || level == 0 {
        return amount;
    }
    let [first, second] = book.progression.experience.mentor_levels;
    let [one, two, three] = book.progression.experience.mentor_share;
    let share = if level <= first {
        one
    } else if level <= second {
        two
    } else {
        three
    };
    amount.saturating_add((amount as f32 * share).ceil() as i32)
}

/// The global TSL's scripts read the player's level from.
pub const PC_LEVEL: &str = "G_PC_LEVEL";

/// XP the party gains is the player's character's too (TSL's
/// `CSWSCreature::ReceiveExperience`, for its player character): it tells
/// the campaign's scripts the level that XP reaches, its own and each after
/// it the XP is enough for (`CSWSCreatureStats::GetPotentialLevel`), in
/// `G_PC_LEVEL` where the global catalogue declares it (K1's does not; a
/// module with none, any).
/// Read by the quest rewards and random loot (`a_give_quest_ls`,
/// `k_inc_treas_k2`).
pub(crate) fn tell_pc_level(library: &Library, view: &View, state: &mut State) {
    if state.is_object_switch() {
        return;
    }
    let declared = super::engine::declared(view.module, PC_LEVEL, crate::module::Global::Number);
    let level = view
        .party
        .first()
        .and_then(|pc| view.thing(*pc))
        .and_then(|thing| thing.character)
        .map(|character| character.worn.level);
    if let (true, Some(level)) = (declared, level) {
        let xp = state.xp(state.first_learner());
        let reached = library.classes().potential_level(level, xp);
        super::state::set_global(&mut state.numbers, PC_LEVEL, i32::from(reached));
    }
}

/// The holder that keeps the first seat's own character's XP while the seat
/// plays a companion (`SwitchPlayerCharacter`). Both executables save that
/// character out of the area when they switch (TSL) or leave it out of the
/// party (K1), and they hand experience only to the party's members and the
/// character played. So the experience gained
/// meanwhile never reaches the player's own character. TSL's prologue gives
/// T3-M4 experience that the Exile does not have on Peragus.
pub const SWITCHED_OUT: u32 = 0x7e00_0004;

/// Base holder for the own XP of a creature added to the party table by
/// `AddAvailableNPCByObject` before it joins the party (`npc` added to
/// this base). Stored in `State::xp` so saves carry it without a format
/// bump.
const OWN_NPC_XP_BASE: u32 = 0x7e00_0100;

fn own_npc_xp_holder(npc: u8) -> u32 {
    OWN_NPC_XP_BASE + u32::from(npc)
}

impl State {
    /// The first seat switches to a companion: its own character's XP, the
    /// party's now, is put aside (`SWITCHED_OUT`).
    pub(crate) fn put_aside_xp(&mut self) {
        let xp = self.xp(self.first_learner());
        self.xp.insert(SWITCHED_OUT, xp);
    }

    /// Whose experience the first player's characters have (`learner`).
    pub fn first_learner(&self) -> u32 {
        self.learner(PARTY)
    }

    /// The first seat plays its own character again: the party's XP is the
    /// XP put aside at the switch. What the party gained meanwhile is lost
    /// to every member, as the party shares one pool. A game saved during a
    /// switch by a build before this rule has nothing put aside and keeps
    /// the party's XP.
    pub(crate) fn take_back_xp(&mut self) {
        if let Some(xp) = self.xp.remove(&SWITCHED_OUT) {
            self.xp.insert(self.first_learner(), xp);
        }
    }

    /// Records the own XP of a creature added by `AddAvailableNPCByObject`
    /// while it has not joined the party (`AddPartyMember`).
    pub(crate) fn keep_npc_own_xp(&mut self, npc: u8, xp: i32) {
        self.xp.insert(own_npc_xp_holder(npc), xp.max(0));
    }

    /// Drops the recorded own XP for companion `npc` once it joins the
    /// party or leaves the party table.
    pub(crate) fn clear_npc_own_xp(&mut self, npc: u8) {
        self.xp.remove(&own_npc_xp_holder(npc));
    }

    /// Applies the XP pool when switching to companion `npc`: an unjoined
    /// creature added by object uses its own XP rather than the party's,
    /// while a party companion restores the party's XP from `SWITCHED_OUT`.
    pub(crate) fn apply_switched_xp(&mut self, npc: u8) {
        let first = self.first_learner();
        if let Some(own) = self.xp.get(&own_npc_xp_holder(npc)).copied() {
            self.xp.insert(first, own);
        } else if let Some(stashed) = self.xp.get(&SWITCHED_OUT).copied() {
            self.xp.insert(first, stashed);
        }
    }

    /// Whether the first seat is currently switched to an unjoined NPC added
    /// by `AddAvailableNPCByObject` (such as B-4D4 or Remote), which keeps its
    /// own XP pool instead of levelling from the Exile's party. Template
    /// switches (such as T3-M4 in TSL's prologue) do not set `own_npc_xp_holder`
    /// and may still level normally.
    pub fn is_object_switch(&self) -> bool {
        self.party.switched.is_some_and(|npc| {
            !self.party.members.contains(&npc) && self.xp.contains_key(&own_npc_xp_holder(npc))
        })
    }

    /// `holder`'s XP.
    pub fn xp(&self, holder: u32) -> i32 {
        self.xp.get(&holder).copied().unwrap_or(0)
    }

    /// `holder`'s XP set to `xp` (never below 0), as a tool outside play
    /// sets it (the save editor).
    pub fn set_xp(&mut self, holder: u32, xp: i32) {
        self.xp.insert(holder, xp.max(0));
    }

    /// `holder` gains `amount` (loses, if negative; never below 0); what
    /// it gained.
    pub fn give_xp(&mut self, holder: u32, amount: i32) -> i32 {
        let was = self.xp(holder);
        let now = was.saturating_add(amount).max(0);
        self.xp.insert(holder, now);
        now - was
    }

    /// The party gains `amount` for what `by` did, every player told. With
    /// experience of their own the players here gain it, each of them all of it
    /// (`earners`). When each group has its own, their groups gain it once.
    /// Gives the most that somebody gained.
    pub(crate) fn reward(
        &mut self,
        view: &View,
        by: Option<u32>,
        amount: i32,
        notices: &mut Vec<(Option<ObjectId>, Notice)>,
    ) -> i32 {
        if !self.has_several_learners() {
            let gained = self.give_xp(PARTY, amount);
            if gained != 0 {
                notices.push((None, Notice::Experience(gained)));
            }
            return gained;
        }
        let mut most = 0;
        let mut learners: BTreeMap<u32, i32> = BTreeMap::new();
        for player in earners(view, self, by) {
            let learner = self.learner(player.own);
            let gained = match learners.get(&learner) {
                Some(gained) => *gained,
                None => self.give_xp(learner, amount),
            };
            learners.insert(learner, gained);
            if gained != 0 {
                let body = ObjectId(player.acts);
                notices.push((Some(body), Notice::Experience(gained)));
            }
            most = if gained.abs() > i32::abs(most) {
                gained
            } else {
                most
            };
        }
        if learners.is_empty() && self.mods.own.experience == Belonging::Group {
            // No player is here. The first one's group gains it, as the party does.
            most = self.give_xp(self.first_learner(), amount);
        }
        most
    }
}

impl Out {
    /// The party gains `amount` (`State::reward`); how much it gained.
    pub(super) fn reward(
        &mut self,
        view: &View,
        state: &mut State,
        by: Option<u32>,
        amount: i32,
    ) -> i32 {
        state.reward(view, by, amount, &mut self.notices)
    }

    /// The party gains `amount` from the story (a quest's, a plot's, a
    /// script's gift to a player's character), which KOTOR's status
    /// summary tells; a kill's or a trap's it does not. Every player here
    /// gains it, when each has experience of their own.
    pub(super) fn story_xp(&mut self, view: &View, state: &mut State, amount: i32) {
        let gained = self.reward(view, state, None, amount);
        if gained != 0 {
            self.statuses.push(StatusKind::Xp(gained));
        }
    }
}

impl Engine<'_> {
    /// The XP routines, and `GetJournalQuestExperience`.
    pub(super) fn xp_call(&mut self, bound: Bound, args: &[Value]) -> Value {
        let experience = self.library.experience();
        match bound {
            Bound::GiveXPToCreature | Bound::SetXP => {
                let who = object(args, 0);
                let holder = holder(self.view, self.state, who);
                let amount = int(args, 1);
                let amount = match bound {
                    Bound::SetXP => amount.max(0) - self.state.xp(holder),
                    _ => amount,
                };
                if self.state.is_learner(holder) && bound == Bound::GiveXPToCreature {
                    let amount = mentor_with_rules(self.view, self.state, amount, self.book);
                    // Told only when it is given a player's character.
                    if self.is_pc(who) {
                        self.out.story_xp(self.view, self.state, amount);
                    } else {
                        self.out.reward(self.view, self.state, None, amount);
                    }
                    tell_pc_level(self.library, self.view, self.state);
                } else {
                    self.state.give_xp(holder, amount);
                }
                Value::Int(0)
            }
            Bound::GetXP => {
                let holder = holder(self.view, self.state, object(args, 0));
                Value::Int(self.state.xp(holder))
            }
            Bound::GivePlotXP => {
                let xp = experience.plot_named(text(args, 0)).unwrap_or(0);
                let share = i64::from(xp) * i64::from(int(args, 1)) / 100;
                let share = share.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                let share = mentor_with_rules(self.view, self.state, share, self.book);
                self.out.story_xp(self.view, self.state, share);
                tell_pc_level(self.library, self.view, self.state);
                Value::Int(0)
            }
            _ => {
                let plot = self.library.quests().get(text(args, 0)).map(|q| q.plot);
                Value::Int(plot.and_then(|row| experience.plot(row)).unwrap_or(0))
            }
        }
    }
}
