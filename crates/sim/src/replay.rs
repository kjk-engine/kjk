//! Recording and replay: the starting snapshot, then every tick's input and
//! milliseconds, and the modules installed on the way. Playing a recording
//! steps a world from the start with `StepReason::Replay`, installing each
//! module after the tick it was installed after; hashes taken while
//! recording (and each install's announced state) say whether it still
//! comes out the same, and if not, near which tick it left.

use crate::input::TickInput;
use crate::install::{Announcement, InstallError};
use crate::save::ScriptVmState;
use crate::snapshot::{Snapshot, SnapshotHash};
use crate::wire::{DecodeError, Reader, Versions, Writer};
use crate::world::{Level, LevelId, SimWorld, StepReason, step};

const MAGIC: &[u8; 4] = b"KJKR";
/// The oldest `KJKR` version `Recording::decode_converting` accepts for the
/// converted replay corpus check (Phase 2B.0's baseline).
pub const CONVERTING_OLDEST: u32 = 60;
/// 2: commands carry view angles (I13). 3: the level it starts in, module
/// installs (I14). 4: a tick's command count takes two bytes (every seat
/// fits). 5: announcements carry their seats. 6: commands carry the weapon
/// and power selected (I23). 8: the scripts' state at the start (I16).
/// 9: with perception (I17). 10: combat rounds, effects (C14). 11:
/// listeners (shouts), random walks. 12: lasting effects. 13: visual
/// effects carried, effects at a place. 14: conversations (I18). 15: ticks
/// carry the seats' actions (I21's containers). 16: heartbeats
/// removed (`RemoveHeartbeat`). 17: the scripts' state as a save's (`KJKV`
/// 21: the party table's switch, `SwitchPlayerCharacter`). 18: the
/// scripts' state as a save carries it (`KJKV` 22). 19: as `KJKV` 24 does
/// (the factions' standing, location globals). 20: and its conversations'
/// placed cameras (`KJKV` 25). 21: as `KJKV` 26 (the party table's kept
/// companions). 22: as `KJKV` 27. 23: as `KJKV` 28. 24: as `KJKV` 29 (main's
/// cameras with the second engine-smells batch). 25: as `KJKV` 30. 26: as
/// `KJKV` 31 (the traps' state). 27: as `KJKV` 32 (items' properties,
/// sheets' gear). 28: as `KJKV` 33 (the dead's remains, creatures' gold).
/// 29: as `KJKV` 34 (Security as a skill's use). 30: as `KJKV` 38 (the
/// pazaak match's player). 31: as `KJKV` 39 and 40 (the companion leading
/// in an event waiting; a conversation's listener, joined bodies, party,
/// lock, request, wait and the match its line dealt; the asker of an event
/// waiting and of a queued conversation; the host's answer to a request,
/// `Action::Request`; the answer byte's 30 places and Leave; the pazaak
/// matches, each player's, and their watchers; `Action::Watch`). 32: as
/// `KJKV` 41 (a conversation's camera angle, its nodes' angles, the line's
/// pair and its turn and head-follow locks). 33: commands carry the
/// crosshair line (`Command::aim`).
/// 34: the party table keeps a companion's template made available by template
/// (`party::Npc::template_data`).
/// 35: a take names the item's script id (`Action::Take::item`), not a slot.
/// 36: a seat may cast any power it knows from its power list (`Action::Cast`,
/// a new action code, 55).
/// 37: an arena order knocks the seat's body out in a chosen JA death
/// (`ArenaOrder::Down`, arena order code 3).
/// 38: a seat may choose the next feat attack of the weapon in a hand
/// (`Action::NextFeat`, a new action code, 57).
/// 39: a seat may pick the kind its item key uses (`Action::PickItem`, a new
/// action code, 58).
/// 40: a seat may tell the in-game page it shows (`Action::SubScreen`, a new
/// action code, 59).
/// 41: a player may return to the Ebon Hawk from the map page
/// (`Action::ReturnToShip`, code 60).
/// 42: a seat may take or put part of a stack in a container
/// (`Action::Take::count`, `Action::Put::count`; new action codes 61 and 62).
/// 43: a command carries its held duel bits, block and kick (`Command::holds`).
/// 44: a seat may pick a character's stance set (`Action::PickStance`, a new
/// action code), and a recording names the stance sets it needs
/// (`Recording::stances`).
/// 45: as `KJKV`: a corpse keeps when it died and the code its body waits for.
/// 46: a command's selected power is a `spells.2da` row of two bytes
/// (`Command::force`).
/// 47: a seat may change a party member's action bar and choose a feat attack
/// from it (`Action::Bar`, `Action::Feat`, new action codes 65 and 66).
/// 48: a seat may ready a grenade or put it away (`Action::Grenade`, new action
/// code 67).
/// 49: the snapshot a replay starts from keeps one bar of block points and no
/// mishap count, fatigued mark, drained mark or decay time.
/// 50: the snapshot a replay starts from keeps the forty-two new fields of a
/// blade wielder's pace and the three new fields of its duel.
/// 51: the snapshot a replay starts from keeps whether the session plays with
/// targeted blocks, each saber's camera turn, and the striker's move of each
/// held hit, and each saber's late swing.
/// 52: a seat may set the mine kit it chose on a lock (`Action::Mine::kit`, new
/// action code 68).
/// 53: a bar edit can put a device on the bar (`bar::Content::Device`).
/// 54: the recording's script state keeps where the loading screens' hints
/// stand (`script::State::hints`).
/// 55: a seat past the first may take a companion no player controls
/// (`Action::Play`, new action code 69).
/// 56: the recording's start keeps the reply shown before it runs, as `KJKS`
/// and `KJKV` do; a seat may say whether it joins nearby conversations and
/// whether a screen is open (`Action::JoinTalks`, `Action::Screen`, new action
/// codes).
/// 57: an arena order may rebuild a character in one or two classes, set an
/// attribute, a skill or the alignment, or restore the starting character
/// (`ArenaOrder::Rebuild` to `ArenaOrder::Restore`, arena order codes 4 to 8).
/// 58: a console order may run a script with parameters (`CheatOrder::Script`,
/// cheat order code 10).
/// 59: a player may send a console order that changes the game
/// (`Action::Cheat`, action code 75, cheat order codes 0 to 9).
/// 60: a feat attack action may name Shield Breaker
/// (`FeatLine::ShieldBreaker`).
/// 61: Phase 2B: mod input bits (`Command::extra`) and mod actions
/// (`Action::Mod`, tag 81).
/// 62: a player can turn a switchable `[sim]` mod on or off
/// (`Action::SetModMode`, tag 82).
/// 63: the first seat sets the co-op unpause rule or forces a resume
/// (`Action::Unpause`, tag 83), a player sets a party member's AI style
/// (`Action::AiStyle`, tag 84), and a player bashes a locked door or placeable
/// (`Action::Bash`, tag 85).
/// 64: retires `Action::Unpause` (tag 83); older replays read and drop tag 83
/// and its byte, and any seat's `Action::Resume` ends a pause.
/// 65: a player's routed target-walk in GroundNav mode requests a validated
/// link crossing (`Action::CrossLink`, tag 86).
/// 66: a command's held flags take two bytes (`Command::holds`).
/// 67: optional trailing `CMB1` section naming the built-in combat modes `(id,
/// version)` registered on the level that made the recording.
/// 68: optional trailing `NOJA` section marking a JA-free recording.
/// 69: a seat may pick the mine kit its mine key lays (`Action::PickMine`, tag
/// 87).
/// 70: multi-cell
/// `Action::InCell`/`ActivateCell`/`DemoteCell`/`DiscardCell`/`RebaseFrame` and
/// optional universe stream, which marks the ticks in which a cell leased ids.
/// 71: a recording's scripts are in the new save format
/// 72: the host's action `CellReady` says when a player's client has loaded a
/// cell, or no longer has it. In a recording of several cells, a new entry says
/// that the host refused a cell's request for a new module.
const VERSION: u32 = 72 + crate::pending::REPLAY;

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedTick {
    pub msec: u32,
    pub input: TickInput,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    /// The rate it was recorded at, for reports; each tick carries its own
    /// milliseconds.
    pub hz: u32,
    /// The level `start` is in: a replay refuses any other.
    pub level: LevelId,
    pub start: Snapshot,
    /// The scripts' state at `start` (what a save would carry with it).
    pub script: ScriptVmState,
    /// From `start.tick + 1` on.
    pub ticks: Vec<RecordedTick>,
    /// The hash after every `every` ticks: (tick, hash).
    pub checkpoints: Vec<(u64, SnapshotHash)>,
    /// The hash after the last tick.
    pub end: SnapshotHash,
    /// The modules installed, in order, each after its tick.
    pub installs: Vec<Announcement>,
    /// The stance sets the world played at `start`, each by its name and
    /// its digest (`SimWorld::stance_ids`). The list is the level's under
    /// MDA, and empty under JA's rules. A replay needs a level whose list is
    /// exactly this one (`check_stances`). A recording read from a flight
    /// recorder's segment has `None`, because a segment does not carry the
    /// list, and its sets are not checked.
    pub stances: Option<Vec<(String, [u8; 32])>>,
    /// The digest of the mod profile the recording was made with
    /// (`Level::profile_digest`): `Some(None)` without a profile. A replay
    /// needs a level built with the same profile (`check_profile`). A
    /// recording read from a flight recorder's segment has `None`, because a
    /// segment does not carry it, and its profile is not checked.
    pub profile: Option<Option<[u8; 32]>>,
    /// True when the recording carried the pre-Phase-3 `PROF` (v1) profile
    /// digest format rather than the sim-only `PRF2` (v2) format.
    pub profile_legacy_v1: bool,
    /// Built-in native combat modes `(id, version)` registered on the level
    /// that made the recording (`Level::combat_modes().mode_versions()`).
    /// `None` for older recordings made before `CMB1` and for flight-recorder
    /// segments, which are not checked.
    pub combat_modes: Option<Vec<(String, String)>>,
    /// True when the recording was made under a JA-free (`odyssey_only`)
    /// session policy (`NOJA` trailing tag), so a JA-owning machine replays it
    /// on `AnimTable::stand_in()`.
    pub ja_free: bool,
}

/// Optional trailing tag (`NOJA`) marking a recording captured in a JA-free
/// (`odyssey_only`) session. Written only when `ja_free` is true so existing
/// recordings stay byte-identical.
const JA_FREE_TAG: &[u8; 4] = b"NOJA";

/// Legacy pre-Phase-3 tag (`PROF`, v1) naming a recording's raw-folder mod
/// profile digest.
const PROFILE_TAG: &[u8; 4] = b"PROF";
/// Phase 3+ tag (`PRF2`, v2) naming a recording's sim-only mod profile digest.
/// Only a recording made with a profile writes it, so unmodded recordings are
/// unchanged.
const PROFILE_TAG_V2: &[u8; 4] = b"PRF2";
/// Optional tag (`CMB1`) naming the built-in combat modes `(id, version)`
/// registered on the level that made the recording. Written only when at least
/// one built-in mode is registered, so recordings without built-in modes stay
/// unchanged.
const COMBAT_MODES_TAG: &[u8; 4] = b"CMB1";

/// Collects a recording while a host steps: the ticks kept as the
/// recording's file has them (a few bytes each, where a `TickInput` held
/// is hundreds), for a session of hours.
pub struct Recorder {
    recording: Recording,
    ticks: Writer,
    count: u64,
    every: u64,
}

impl Recorder {
    /// Starts from the snapshot the world is at in `level`, hashing every
    /// `every` ticks. `stances` are the stance sets that world plays
    /// (`SimWorld::stance_ids`, or `played_ids` with the start's rules).
    /// The recording names the level (`Level::id`) and the digest of the mod
    /// profile it was built with (`Level::profile_digest`).
    pub fn new(
        hz: u32,
        start: Snapshot,
        level: &Level,
        every: u64,
        stances: Vec<(String, [u8; 32])>,
    ) -> Self {
        let end = start.hash();
        Recorder {
            recording: Recording {
                hz,
                level: level.id(),
                start,
                script: ScriptVmState::default(),
                ticks: Vec::new(),
                checkpoints: Vec::new(),
                end,
                installs: Vec::new(),
                stances: Some(stances),
                profile: Some(level.profile_digest()),
                profile_legacy_v1: false,
                // The encoding writes no modes section for an empty list, so
                // an empty list is kept as `None`, the value decoding gives.
                combat_modes: Some(level.combat_modes().mode_versions())
                    .filter(|modes| !modes.is_empty()),
                ja_free: level.odyssey_only(),
            },
            ticks: Writer::default(),
            count: 0,
            every: every.max(1),
        }
    }

    /// The scripts' state the world started from (`SimWorld::script_state`),
    /// for a world whose scripts may run.
    pub fn with_script(mut self, script: ScriptVmState) -> Self {
        self.recording.script = script;
        self
    }

    /// A module installed after the last recorded tick.
    pub fn install(&mut self, announcement: Announcement) {
        self.recording.installs.push(announcement);
    }

    /// One stepped tick: what went in, and the snapshot that came out.
    pub fn record(&mut self, msec: u32, input: &TickInput, after: &Snapshot) {
        encode_tick(msec, input, &mut self.ticks);
        self.count += 1;
        if self.count.is_multiple_of(self.every) {
            self.recording.checkpoints.push((after.tick, after.hash()));
        }
    }

    /// Ends the recording at `last`, the latest snapshot.
    pub fn finish(mut self, last: &Snapshot) -> Recording {
        let mut ticks = Reader::new("recorded ticks", &self.ticks.0);
        self.recording.ticks = (0..self.count)
            .map(|_| decode_tick(&mut ticks).expect("the recorder's own encoding"))
            .collect();
        self.recording.end = last.hash();
        self.recording
    }

    /// The same as its file (`Recording::encode`), the ticks written as
    /// they were kept, none decoded.
    pub fn finish_encoded(mut self, last: &Snapshot) -> Vec<u8> {
        self.recording.end = last.hash();
        self.recording.encode_with(self.count, &self.ticks.0)
    }
}

/// Where a replay stopped matching its recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Divergence {
    /// The first checkpoint (or the end) that differed; the cause lies at
    /// or before it, after the previous checkpoint.
    pub tick: u64,
    pub recorded: SnapshotHash,
    pub replayed: SnapshotHash,
    /// Why, when it was not the state: a level or install that failed.
    pub reason: Option<String>,
}

/// Which point of a replay a kept checkpoint snapshot belongs to, for
/// `kjk sim replay --keep-checkpoints` and `--converted` (`docs/EQUIVALENCE.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointPoint {
    /// A periodic checkpoint recorded at `tick`.
    Tick(u64),
    /// Right after module install `index` (0-based) at `tick`.
    Install { index: usize, tick: u64 },
    /// The final snapshot at the end of the recording at `tick`.
    End(u64),
}

impl CheckpointPoint {
    /// The file name under a recording's checkpoints directory.
    pub fn file_name(self) -> String {
        match self {
            CheckpointPoint::Tick(tick) => format!("tick-{tick:010}.kjks"),
            CheckpointPoint::Install { index, tick } => {
                format!("install-{index:04}-{tick:010}.kjks")
            }
            CheckpointPoint::End(tick) => format!("end-{tick:010}.kjks"),
        }
    }
}

impl Recording {
    /// Whether the world `start` makes in `level` plays exactly the stance
    /// sets this recording names. That world plays the level's sets when
    /// `start`'s rules are MDA, and none under JA's rules, so a recording
    /// made under JA's rules plays with or without Movie Duels. Otherwise
    /// it is refused with the names of the recording's sets the level
    /// lacks. A recording that names no set is refused with its own error
    /// (`InstallError::NoStanceSets`). A recording whose sets are not known
    /// is not checked.
    pub fn check_stances(&self, level: &Level) -> Result<(), InstallError> {
        let Some(named) = &self.stances else {
            return Ok(());
        };
        let here = crate::world::stances::played_ids(self.start.saber_rules, level);
        if here == *named {
            return Ok(());
        }
        if named.is_empty() {
            return Err(InstallError::NoStanceSets);
        }
        let missing = named
            .iter()
            .filter(|set| !here.contains(set))
            .map(|(name, _)| name.clone())
            .collect();
        Err(InstallError::StanceSets { missing })
    }

    /// Whether `level` was built with the mod profile this recording was
    /// made with: both without a profile, or both with profiles of the same
    /// digest. A recording whose profile is not known is not checked.
    pub fn check_profile(&self, level: &Level) -> Result<(), String> {
        let Some(recorded) = self.profile else {
            return Ok(());
        };
        let here = level.profile_digest();
        if here == recorded {
            return Ok(());
        }
        if self.profile_legacy_v1
            && let Some(legacy) = recorded
        {
            return Err(format!(
                "the recording was made with an older profile digest format (PROF v1, {}); re-record with this build or replay with converted replay checking",
                short_hex(&legacy)
            ));
        }
        let named = |digest: Option<[u8; 32]>| match digest {
            Some(digest) => format!("the mod profile {}", short_hex(&digest)),
            None => "no mod profile".to_string(),
        };
        Err(format!(
            "the recording was made with {}, and this level was built with {}. Replay it with the profile it was made with",
            named(recorded),
            named(here)
        ))
    }

    /// Whether `level` provides every built-in combat mode `(id, version)`
    /// named by this recording's `CMB1` section. Recordings without a `CMB1`
    /// section (such as all older recordings and flight segments) are accepted.
    pub fn check_combat_modes(&self, level: &Level) -> Result<(), String> {
        let Some(recorded) = &self.combat_modes else {
            return Ok(());
        };
        if recorded.is_empty() {
            return Ok(());
        }
        let here = level.combat_modes().mode_versions();
        let mut problems = Vec::new();
        for (id, version) in recorded {
            match here.iter().find(|(have_id, _)| have_id == id) {
                Some((_, have_ver)) if have_ver == version => {}
                Some((_, have_ver)) => {
                    problems.push(format!("{id} (recording {version}, build {have_ver})"));
                }
                None => {
                    problems.push(format!("{id} ({version})"));
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "the recording requires built-in combat modes not available in this build: {}",
                problems.join(", ")
            ))
        }
    }

    /// Whether the recording may play in `level`. Four checks run in this
    /// order: the built-in combat modes (`check_combat_modes`), the mod profile
    /// (`check_profile`), the level's data (`LevelId::check`) and the stance
    /// sets (`check_stances`). Modes and profile are checked first, because a
    /// missing mode or mod changes the level's data too, and only their
    /// messages name the fix.
    pub fn check_level(&self, level: &Level) -> Result<(), String> {
        self.check_combat_modes(level)?;
        self.check_profile(level)?;
        self.level.check(level).map_err(|error| error.to_string())?;
        self.check_stances(level).map_err(|error| error.to_string())
    }

    /// Steps the recording from its start in `level`; the final snapshot,
    /// or where it diverged. A recording that installs modules needs
    /// `play_with`.
    pub fn play(&self, level: &Level) -> Result<Snapshot, Divergence> {
        self.play_with(level, &mut |announcement| {
            Err(format!("no level for {}", announcement.module))
        })
    }

    /// The same, building each installed module's level with `levels`.
    pub fn play_with(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
    ) -> Result<Snapshot, Divergence> {
        self.play_watched(level, levels, &mut |_| {})
    }

    /// The same, showing `watch` every snapshot stepped.
    pub fn play_watched(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        watch: &mut dyn FnMut(&Snapshot),
    ) -> Result<Snapshot, Divergence> {
        self.play_checked(
            level,
            levels,
            watch,
            true,
            &std::sync::Arc::new(rules::RuleBook::defaults()),
        )
    }

    /// The same; with `check_data` false the levels' data need not be what
    /// the recording was made with (another edition, a mod): it steps on,
    /// and says where it diverged. The world plays by `rules`, the rule book
    /// of the mod profile the levels were built with (`RuleBook::defaults`
    /// without one), in every module it goes to.
    pub fn play_checked(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        watch: &mut dyn FnMut(&Snapshot),
        check_data: bool,
        rules: &std::sync::Arc<rules::RuleBook>,
    ) -> Result<Snapshot, Divergence> {
        self.play_keeping_checkpoints(level, levels, watch, &mut |_, _| Ok(()), check_data, rules)
    }

    /// As `play_checked`, and calls `keep` with the snapshot at every
    /// checkpoint it compares, after every module install, and at the end.
    pub fn play_keeping_checkpoints(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        watch: &mut dyn FnMut(&Snapshot),
        keep: &mut dyn FnMut(CheckpointPoint, &Snapshot) -> Result<(), String>,
        check_data: bool,
        rules: &std::sync::Arc<rules::RuleBook>,
    ) -> Result<Snapshot, Divergence> {
        self.play_all(level, levels, watch, keep, None, check_data, rules)
    }

    /// As `play_checked`, and calls `hear` after every tick and after every module install. The
    /// world keeps its events for it (`SimWorld::take_mod_events`).
    pub(crate) fn play_hearing(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        rules: &std::sync::Arc<rules::RuleBook>,
        hear: &mut dyn FnMut(&mut SimWorld),
    ) -> Result<Snapshot, Divergence> {
        self.play_all(
            level,
            levels,
            &mut |_| {},
            &mut |_, _| Ok(()),
            Some(hear),
            true,
            rules,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each caller above leaves some of them out"
    )]
    fn play_all(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        watch: &mut dyn FnMut(&Snapshot),
        keep: &mut dyn FnMut(CheckpointPoint, &Snapshot) -> Result<(), String>,
        mut hear: Option<&mut dyn FnMut(&mut SimWorld)>,
        check_data: bool,
        rules: &std::sync::Arc<rules::RuleBook>,
    ) -> Result<Snapshot, Divergence> {
        let failed = |tick: u64, reason: String| Divergence {
            tick,
            recorded: SnapshotHash([0; 32]),
            replayed: SnapshotHash([0; 32]),
            reason: Some(reason),
        };
        if check_data {
            self.check_level(level)
                .map_err(|error| failed(self.start.tick, error))?;
        }
        // The companions' kept templates the level lacks, as an install and
        // a save's load add them (`install::with_party_templates`). Without
        // them, a recording that starts in a module whose scripts lack a
        // companion's template (HK-47 on the Star Forge) made the companion
        // another way and diverged.
        let level = crate::install::with_party_templates(level.clone(), &self.script.party);
        let mut world = SimWorld::from_snapshot_with_rules(&self.start, level, rules.clone())
            .map_err(|error| failed(self.start.tick, error.to_string()))?;
        world.set_script_state(self.script.clone());
        world.keep_mod_events(hear.is_some());
        let mut checkpoints = self.checkpoints.iter().peekable();
        let mut installs = self.installs.iter().enumerate().peekable();
        let mut last = self.start.clone();
        // The start's installs (made before any tick), then each tick's
        // step and the installs made after it.
        let first = self.start.tick;
        for number in first..=first + self.ticks.len() as u64 {
            if number > first {
                let tick = &self.ticks[(number - first - 1) as usize];
                last = step(
                    &mut world,
                    number,
                    &tick.input,
                    tick.msec,
                    StepReason::Replay,
                );
                watch(&last);
                if let Some(hear) = &mut hear {
                    hear(&mut world);
                }
                if let Some((_, recorded)) = checkpoints.next_if(|(at, _)| *at == number) {
                    let replayed = last.hash();
                    if replayed != *recorded {
                        return Err(Divergence {
                            tick: number,
                            recorded: *recorded,
                            replayed,
                            reason: None,
                        });
                    }
                    keep(CheckpointPoint::Tick(number), &last)
                        .map_err(|reason| failed(number, reason))?;
                }
            }
            while let Some((index, announcement)) = installs.next_if(|(_, a)| a.tick == number) {
                let next = levels(announcement).map_err(|reason| failed(number, reason))?;
                if check_data {
                    announcement
                        .check(&next)
                        .map_err(|mismatch| failed(number, mismatch.to_string()))?;
                }
                last = world
                    .install(next, announcement.arrival())
                    .map_err(|error| failed(number, error.to_string()))?;
                if last.hash() != announcement.after {
                    return Err(Divergence {
                        tick: number,
                        recorded: announcement.after,
                        replayed: last.hash(),
                        reason: Some(format!("installing {}", announcement.module)),
                    });
                }
                keep(
                    CheckpointPoint::Install {
                        index,
                        tick: number,
                    },
                    &last,
                )
                .map_err(|reason| failed(number, reason))?;
                // The world as the module's entry left it, as its host
                // sees it after the install (a recording ending there).
                last = world.snapshot();
            }
        }
        let replayed = last.hash();
        if replayed != self.end {
            return Err(Divergence {
                tick: last.tick,
                recorded: self.end,
                replayed,
                reason: None,
            });
        }
        keep(CheckpointPoint::End(last.tick), &last).map_err(|reason| failed(last.tick, reason))?;
        Ok(last)
    }

    /// Steps a recording decoded through `decode_converting` and compares
    /// each kept checkpoint, module install and the end by
    /// `Snapshot::first_party_hash` against the hashes returned by
    /// `expected`. Used only by the converted replay corpus check
    /// (`docs/EQUIVALENCE.md`).
    pub fn play_converted(
        &self,
        level: &Level,
        levels: &mut dyn FnMut(&Announcement) -> Result<Level, String>,
        watch: &mut dyn FnMut(&Snapshot),
        expected: &mut dyn FnMut(CheckpointPoint) -> Result<Option<SnapshotHash>, String>,
        check_data: bool,
        rules: &std::sync::Arc<rules::RuleBook>,
    ) -> Result<(Snapshot, usize), Divergence> {
        let failed = |tick: u64, reason: String| Divergence {
            tick,
            recorded: SnapshotHash([0; 32]),
            replayed: SnapshotHash([0; 32]),
            reason: Some(reason),
        };
        if check_data {
            self.check_level(level)
                .map_err(|error| failed(self.start.tick, error))?;
        }
        let level = crate::install::with_party_templates(level.clone(), &self.script.party);
        let mut world = SimWorld::from_snapshot_with_rules(&self.start, level, rules.clone())
            .map_err(|error| failed(self.start.tick, error.to_string()))?;
        world.set_script_state(self.script.clone());
        let mut checkpoints = self.checkpoints.iter().peekable();
        let mut installs = self.installs.iter().enumerate().peekable();
        let mut last = self.start.clone();
        let mut checked = 0usize;
        let first = self.start.tick;
        for number in first..=first + self.ticks.len() as u64 {
            if number > first {
                let tick = &self.ticks[(number - first - 1) as usize];
                last = step(
                    &mut world,
                    number,
                    &tick.input,
                    tick.msec,
                    StepReason::Replay,
                );
                watch(&last);
                if checkpoints.next_if(|(at, _)| *at == number).is_some()
                    && let Some(recorded) = expected(CheckpointPoint::Tick(number))
                        .map_err(|reason| failed(number, reason))?
                {
                    let replayed = last.first_party_hash();
                    if replayed != recorded {
                        return Err(Divergence {
                            tick: number,
                            recorded,
                            replayed,
                            reason: None,
                        });
                    }
                    checked += 1;
                }
            }
            while let Some((index, announcement)) = installs.next_if(|(_, a)| a.tick == number) {
                let next = levels(announcement).map_err(|reason| failed(number, reason))?;
                if check_data {
                    announcement
                        .check(&next)
                        .map_err(|mismatch| failed(number, mismatch.to_string()))?;
                }
                last = world
                    .install(next, announcement.arrival())
                    .map_err(|error| failed(number, error.to_string()))?;
                if let Some(recorded) = expected(CheckpointPoint::Install {
                    index,
                    tick: number,
                })
                .map_err(|reason| failed(number, reason))?
                {
                    let replayed = last.first_party_hash();
                    if replayed != recorded {
                        return Err(Divergence {
                            tick: number,
                            recorded,
                            replayed,
                            reason: Some(format!("installing {}", announcement.module)),
                        });
                    }
                    checked += 1;
                }
                last = world.snapshot();
            }
        }
        let end_expected = expected(CheckpointPoint::End(last.tick))
            .map_err(|reason| failed(last.tick, reason))?
            .ok_or_else(|| {
                failed(
                    last.tick,
                    format!(
                        "missing end checkpoint {}",
                        CheckpointPoint::End(last.tick).file_name()
                    ),
                )
            })?;
        let replayed = last.first_party_hash();
        if replayed != end_expected {
            return Err(Divergence {
                tick: last.tick,
                recorded: end_expected,
                replayed,
                reason: None,
            });
        }
        checked += 1;
        Ok((last, checked))
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut ticks = Writer::default();
        for tick in &self.ticks {
            encode_tick(tick.msec, &tick.input, &mut ticks);
        }
        self.encode_with(self.ticks.len() as u64, &ticks.0)
    }

    /// The file, with `count` ticks already encoded (`ticks`) in place of
    /// the recording's own.
    fn encode_with(&self, count: u64, ticks: &[u8]) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(MAGIC);
        out.u32(VERSION);
        out.u32(self.hz);
        self.level.write(&mut out);
        // The file always names a list. A recording whose sets are not known
        // is written with an empty list.
        let stances = self.stances.as_deref().unwrap_or(&[]);
        crate::world::stances::write_ids(&mut out, stances);
        out.section(&self.start.encode());
        let mut script = Writer::default();
        self.script.encode(&mut script);
        out.section(&script.0);
        out.u64(count);
        out.bytes(ticks);
        out.u32(u32::try_from(self.checkpoints.len()).expect("fewer than 2^32 checkpoints"));
        for (tick, hash) in &self.checkpoints {
            out.u64(*tick);
            out.bytes(&hash.0);
        }
        out.bytes(&self.end.0);
        out.u32(u32::try_from(self.installs.len()).expect("fewer than 2^32 installs"));
        for announcement in &self.installs {
            announcement.write(&mut out);
        }
        if let Some(Some(profile)) = self.profile {
            let tag = if self.profile_legacy_v1 {
                PROFILE_TAG
            } else {
                PROFILE_TAG_V2
            };
            out.bytes(tag);
            out.bytes(&profile);
        }
        if let Some(modes) = &self.combat_modes
            && !modes.is_empty()
        {
            out.bytes(COMBAT_MODES_TAG);
            out.u16(u16::try_from(modes.len()).expect("fewer than 2^16 combat modes"));
            for (id, version) in modes {
                out.string(id);
                out.string(version);
            }
        }
        if self.ja_free {
            out.bytes(JA_FREE_TAG);
        }
        out.0
    }

    /// A recording's file (`KJKR`), or a flight recorder's segment
    /// (`KJKF`, `flight::read`).
    pub fn from_file(bytes: &[u8]) -> Result<Self, DecodeError> {
        if crate::flight::sniff(bytes) {
            crate::flight::read(bytes)
        } else {
            Self::decode(bytes)
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        Self::decode_inner(bytes, false)
    }

    /// Decodes a recording made by an older build (back to
    /// `CONVERTING_OLDEST`), converting its start snapshot through the
    /// stored-format decoder and reading ticks according to the recording's
    /// version. Used only by the converted replay corpus check
    /// (`docs/EQUIVALENCE.md`).
    pub fn decode_converting(bytes: &[u8]) -> Result<Self, DecodeError> {
        Self::decode_inner(bytes, true)
    }

    /// The recording version that `bumps/classic-force-push.toml` made. An
    /// older recording has the scripts of the save version before that bump.
    ///
    /// The build numbers only the formats that saves keep (`crate::since`), so
    /// this number is written here. The approved test `classic_force_powers`
    /// fails when it is not the number of the bump.
    pub const CLASSIC_FORCE_PUSH: u32 = 71;

    fn decode_inner(bytes: &[u8], converting: bool) -> Result<Self, DecodeError> {
        let mut input = Reader::new("recording", bytes);
        let replay_version = if converting {
            input.check(MAGIC, CONVERTING_OLDEST, VERSION)?
        } else {
            input.header(MAGIC, VERSION)?;
            VERSION
        };
        let hz = input.u32()?;
        let level = LevelId::read(&mut input)?;
        let stances = crate::world::stances::read_ids(&mut input)?;
        let mut versions = Versions::THIS_BUILD;
        let start = if converting {
            Snapshot::decode_stored(input.section()?, &mut versions)?
        } else {
            Snapshot::decode(input.section()?)?
        };
        // A recording says which snapshot version it has, but not which save
        // version, and its scripts are written as a save writes them. Both
        // versions changed together for world streaming, so a snapshot from
        // before it comes with the scripts from before it. The Classic push
        // changed the scripts and the recording together.
        let m4 = crate::since::snapshot::M4_WORLD_STREAMING;
        if converting && versions.snapshot < m4.1 {
            versions.save = crate::since::save::M4_WORLD_STREAMING.1 - 1;
        } else if replay_version < Self::CLASSIC_FORCE_PUSH {
            versions.save = crate::since::save::CLASSIC_FORCE_PUSH.1 - 1;
        }
        let mut section =
            Reader::new("recording's scripts", input.section()?).with_versions(versions);
        let script = ScriptVmState::decode(&mut section)?;
        section.finish()?;
        let mut input = input.with_versions(versions);
        let count = input.u64()?;
        let mut ticks = Vec::new();
        for _ in 0..count {
            ticks.push(if converting {
                decode_tick_converting(&mut input, replay_version)?
            } else {
                decode_tick(&mut input)?
            });
        }
        let mut checkpoints = Vec::new();
        for _ in 0..input.u32()? {
            checkpoints.push((input.u64()?, SnapshotHash(input.array()?)));
        }
        let end = SnapshotHash(input.array()?);
        let mut installs = Vec::new();
        for _ in 0..input.u32()? {
            installs.push(if converting {
                Announcement::read_converting(&mut input)?
            } else {
                Announcement::read(&mut input)?
            });
        }
        let mut profile = Some(None);
        let mut profile_legacy_v1 = false;
        let mut seen_profile = false;
        let mut combat_modes: Option<Vec<(String, String)>> = None;
        let mut ja_free = false;
        while input.at() < bytes.len() {
            let at = input.at();
            let tag = input.take(PROFILE_TAG.len())?;
            if tag == PROFILE_TAG_V2 {
                if seen_profile {
                    return Err(input.invalid("duplicate recording profile tag", at));
                }
                seen_profile = true;
                profile = Some(Some(input.array()?));
                profile_legacy_v1 = false;
            } else if tag == PROFILE_TAG {
                if seen_profile {
                    return Err(input.invalid("duplicate recording profile tag", at));
                }
                seen_profile = true;
                let digest: [u8; 32] = input.array()?;
                profile = if converting { None } else { Some(Some(digest)) };
                profile_legacy_v1 = true;
            } else if tag == COMBAT_MODES_TAG {
                if combat_modes.is_some() {
                    return Err(input.invalid("duplicate recording combat modes tag", at));
                }
                let count = usize::from(input.u16()?);
                let mut modes = Vec::with_capacity(count);
                for _ in 0..count {
                    let id = input.string()?;
                    let version = input.string()?;
                    modes.push((id, version));
                }
                combat_modes = Some(modes);
            } else if tag == JA_FREE_TAG {
                if ja_free {
                    return Err(input.invalid("duplicate recording JA-free tag", at));
                }
                ja_free = true;
            } else {
                return Err(input.invalid("recording's trailing section tag", at));
            }
        }
        input.finish()?;
        Ok(Recording {
            hz,
            level,
            start,
            script,
            ticks,
            checkpoints,
            end,
            installs,
            stances: Some(stances),
            profile,
            profile_legacy_v1,
            combat_modes,
            ja_free,
        })
    }
}

/// The first 8 bytes of `digest` in hex, for a message.
fn short_hex(digest: &[u8; 32]) -> String {
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn encode_tick(msec: u32, input: &TickInput, out: &mut Writer) {
    out.u16(u16::try_from(msec).expect("a tick is under a minute"));
    input.encode(out);
}

pub(crate) fn decode_tick(input: &mut Reader) -> Result<RecordedTick, DecodeError> {
    let msec = u32::from(input.u16()?);
    Ok(RecordedTick {
        msec,
        input: TickInput::decode(input)?,
    })
}

fn decode_tick_converting(
    input: &mut Reader,
    replay_version: u32,
) -> Result<RecordedTick, DecodeError> {
    let msec = u32::from(input.u16()?);
    Ok(RecordedTick {
        msec,
        input: TickInput::decode_with_retired(input, replay_version < VERSION)?,
    })
}
