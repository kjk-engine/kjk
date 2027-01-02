//! What the authority tells one player, outside the snapshot: why an
//! action came to nothing, what a script said to it, a screen a script
//! opens for it. The notices since the last `SimWorld::take_notices` are
//! the authority's only; its host sends them on.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;

use crate::input::Seat;
use crate::kv::{decode_kv_value, encode_kv_value};
use sim_core::InternId;
use sim_core::cold_cx::KvValue;
use sim_core::screens::Page;
use sim_core::wire::{ByteReader as Reader, DecodeError, Writer};

pub use sim_core::hooks::ModNotice;

/// Why a feat or power cannot be picked during level-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpickable {
    /// The class list does not contain it.
    NotTheClass,
    /// It is known already.
    Known,
    /// It needs this feat (or power) first.
    Needs(u16),
    /// It needs this total level.
    Level(u8),
    /// It needs this base attack bonus.
    Bab(u8),
    /// It needs this ability (`Ability` order) at least this score.
    Ability(u8, u8),
}

/// Why a level-up request was refused (`Notice::LevelRefused`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelRefusal {
    /// The party has too little XP for the level.
    Experience,
    /// The character may not take a level in this class (`classes.2da` row).
    Class(u8),
    /// The level's ability point is left unspent, or spent where none is granted.
    Ability,
    /// More feats are picked than the level allows.
    Feats(u8),
    /// More powers are picked than the level allows.
    Powers(u8),
    /// A skill (`skills.2da` row) is raised past the maximum ranks for the level.
    Ranks { skill: u8, most: u8 },
    /// More skill points are spent than the level allows.
    SkillPoints { spent: u16, had: u16 },
    /// A feat (`feat.2da` row) the character may not pick, and why.
    Feat(u16, Unpickable),
    /// A power (`spells.2da` row) the character may not pick, and why.
    Power(u16, Unpickable),
}

/// What became of a cheat order (`Notice::Cheat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatOutcome {
    /// The order succeeded.
    Done,
    /// The cheat rule is Off.
    Off,
    /// The cheat rule lets only the host cheat.
    HostOnly,
    /// The order names another player's character or companion.
    NotYours,
    /// The order names an unknown template, script, tag, or object.
    Unknown,
    /// The order would kill a party member or a protected story creature.
    Protected,
    /// The order works only on arena test levels.
    ArenaOnly,
    /// The vehicle that the order names does not fit anywhere near the
    /// player's character.
    NoRoom,
    /// The vehicle that the order names cannot move where the player's character
    /// is. It is a spaceship on a planet, or a ground vehicle in space.
    WrongPlace,
    /// The parts that the order names are not for the vehicle that the player's
    /// character sits in, or the character sits in none.
    WrongVehicle,
}

/// Per-tick collector enforcing hard count and byte limits on discrete
/// `Notice::Mod` messages emitted by simulation hooks and native modes.
#[derive(Debug, Default)]
pub struct ModNoticeSink {
    per_mod: BTreeMap<u16, (usize, usize)>,
    per_seat: BTreeMap<u8, (usize, usize)>,
    out: Vec<(Seat, ModNotice)>,
    dropped: usize,
}

impl ModNoticeSink {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pushes one mod notice for `seat` (or broadcasts to `0..seat_count` when
    /// `seat` is `None`). Enforces payload, per-mod, and per-seat caps.
    pub fn push(
        &mut self,
        seat: Option<Seat>,
        mod_index: u16,
        tag: u16,
        payload: Vec<u8>,
        seat_count: u8,
    ) -> bool {
        use sim_core::hooks::wasm::{
            MAX_MOD_NOTICE_BYTES_PER_MOD_TICK, MAX_MOD_NOTICE_BYTES_PER_SEAT_TICK,
            MAX_MOD_NOTICE_PAYLOAD, MAX_MOD_NOTICES_PER_MOD_TICK, MAX_MOD_NOTICES_PER_SEAT_TICK,
        };
        let len = payload.len();
        if len > MAX_MOD_NOTICE_PAYLOAD {
            self.dropped += 1;
            return false;
        }
        let mod_slot = self.per_mod.entry(mod_index).or_insert((0, 0));
        if mod_slot.0 + 1 > MAX_MOD_NOTICES_PER_MOD_TICK
            || mod_slot.1 + len > MAX_MOD_NOTICE_BYTES_PER_MOD_TICK
        {
            self.dropped += 1;
            return false;
        }
        let targets: Vec<u8> = match seat {
            Some(s) => vec![s.0],
            None => (0..seat_count.max(1)).collect(),
        };
        let mut accepted_any = false;
        for s in targets {
            let seat_slot = self.per_seat.entry(s).or_insert((0, 0));
            if seat_slot.0 + 1 > MAX_MOD_NOTICES_PER_SEAT_TICK
                || seat_slot.1 + len > MAX_MOD_NOTICE_BYTES_PER_SEAT_TICK
            {
                self.dropped += 1;
                continue;
            }
            seat_slot.0 += 1;
            seat_slot.1 += len;
            self.out.push((
                Seat(s),
                ModNotice {
                    mod_index,
                    tag,
                    payload: payload.clone(),
                },
            ));
            accepted_any = true;
        }
        if accepted_any {
            mod_slot.0 += 1;
            mod_slot.1 += len;
        }
        accepted_any
    }

    /// How many notices were dropped due to payload, per-mod, or per-seat caps.
    #[inline]
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// Drains all accepted notices and resets per-tick counters.
    #[inline]
    pub fn drain(&mut self) -> Vec<(Seat, ModNotice)> {
        self.per_mod.clear();
        self.per_seat.clear();
        self.dropped = 0;
        std::mem::take(&mut self.out)
    }
}

/// A screen the games' scripts open for a player (the GUI natives), with
/// what it is about (objects by script object id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// `OpenStore`: the store object, its extra markup and markdown (%).
    Store {
        store: u32,
        markup: i32,
        markdown: i32,
    },
    /// `ShowUpgradeScreen`: the item, or none.
    Upgrade { item: Option<u32> },
    /// TSL's `ShowUpgradeScreen` with item creation (`ShowChemical…` for the
    /// lab station): the bench as it stands for its player (told again
    /// after each breakdown or item made).
    Workbench(Bench),
    /// `ShowLevelUpGUI`.
    LevelUp,
    /// `ShowPartySelectionGUI` (`open`), or the party screen a player
    /// opened (`Action::ShowParty`): the party table as it stands.
    PartySelection(Roster),
    /// `PopUpDeathGUIPanel`.
    Death,
    /// `DisplayMessageBox`: the text's strref.
    MessageBox { strref: i32 },
    /// `PlayMovie`, `StartNewModule`'s movies, TSL's `PlayMovieQueue`: the
    /// movie's resref, lowercase, padded with zeros; whether a skip ends it
    /// (`QueueMovie`'s `nSkippable`; the rest are); the queue's run it plays
    /// in (0: alone): a skip of a skippable one ends the rest of its run,
    /// as KOTOR's player drops the rest of its list.
    Movie {
        name: [u8; 16],
        skippable: bool,
        run: u16,
    },
    /// TSL's and K1's `ShowTutorialWindow`: the `tutorial.2da` row whose
    /// window shows (its `Message_PC0` to `2`).
    Tutorial { row: u8 },
    /// TSL's `DisplayDatapad`: the item (its template) whose
    /// `DescIdentified` shows in the message box.
    Datapad { template: String },
    /// `ShowGalaxyMap`: the planet it opens on (`planetary.2da` row; none
    /// for one no row can be, as K1's `k_pebn_galaxy` asks with -1 where
    /// it knows no planet for `K_CURRENT_PLANET`: Yavin Station's 55), and
    /// the planets the scripts made available and selectable then (bit n:
    /// row n); the host travels with `Action::Travel`. `sites` are the
    /// sites of the star systems of mods that the map offers beside them, by
    /// the numbers of their records; the host travels there with
    /// `Action::TravelTo`.
    GalaxyMap {
        planet: Option<u8>,
        available: u32,
        selectable: u32,
        sites: Vec<InternId>,
    },
    /// `EndGame(FALSE)`: the game is over, without the death screen: the
    /// main menu, once credits rolling have rolled (K1's ending, after its
    /// credits started; Manaan's life sentence, at once). With its death
    /// screen it is a loss instead (`Snapshot::lost`).
    End,
    /// `StartCreditSequence`: the credits roll (K1's ending).
    Credits,
    /// `PlayPazaak`: a match began; its table is the snapshot's
    /// (`Snapshot::pazaak`), which the screens follow.
    Pazaak,
    /// TSL's `ShowSwoopUpgradeScreen`: the swoop bike's upgrades (the
    /// executable's `ShowSwoopUpgradeScreen(OBJECT_INVALID)`).
    SwoopUpgrade,
    /// The Debug Mode map's terminal, used by the seat's body
    /// (`world::arena`): the page that changes a party member.
    DebugTerminal,
    /// A screen of a mod opens or closes, or there is something new on it.
    OfMod(ModScreen),
}

/// What a mod shows to a player on a screen of its own (`kjk.view_tables@1`,
/// `docs/modding-sdk/screens.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModScreen {
    /// The name has the mod in front, such as `my-mod:market_terminal`.
    Open { screen: String },
    /// The screen of a mod that is open closes.
    Close,
    /// The screens of the mod show the value where they name it, such as `mod:my-mod:credits`.
    Value {
        mod_id: String,
        key: String,
        value: KvValue,
    },
    /// Rows of a table (`mod_abi::screens::Page`).
    Page { mod_id: String, page: Box<[u8]> },
}

impl ModScreen {
    fn encode(&self, out: &mut Writer) {
        match self {
            Self::Open { screen } => {
                out.u8(0);
                out.string(screen);
            }
            Self::Close => out.u8(1),
            Self::Value { mod_id, key, value } => {
                out.u8(2);
                out.string(mod_id);
                out.string(key);
                encode_kv_value(value, out);
            }
            Self::Page { mod_id, page } => {
                out.u8(3);
                out.string(mod_id);
                out.section(page);
            }
        }
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Open {
                screen: input.string()?,
            },
            1 => Self::Close,
            2 => Self::Value {
                mod_id: input.string()?,
                key: input.string()?,
                value: decode_kv_value(input)?,
            },
            3 => {
                let mod_id = input.string()?;
                let page = input.section()?;
                Page::read(page).ok_or_else(|| input.invalid("page of a table", at))?;
                Self::Page {
                    mod_id,
                    page: page.into(),
                }
            }
            _ => return Err(input.invalid("screen of a mod", at)),
        })
    }
}

/// A workbench or lab station a script opened (`Screen::Workbench`): the
/// item it upgrades alone, if any; the party member whose skills it uses;
/// whether upgrading may be chosen; the item creation table it lists
/// (`inventory::workshop`); the lab station's (chemicals) or the
/// workbench's (components); and how many of them the party has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bench {
    pub item: Option<u32>,
    pub maker: u32,
    pub upgrade: bool,
    pub list: String,
    pub lab: bool,
    pub stock: i32,
}

impl Bench {
    fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.item.is_some()));
        out.u32(self.item.unwrap_or(0));
        out.u32(self.maker);
        out.u8(u8::from(self.upgrade) | u8::from(self.lab) << 1);
        out.string(&self.list);
        out.u32(self.stock as u32);
    }

    fn decode(input: &mut Reader) -> Result<Bench, DecodeError> {
        let some = input.u8()? != 0;
        let item = input.u32()?;
        let maker = input.u32()?;
        let flags = input.u8()?;
        Ok(Bench {
            item: some.then_some(item),
            maker,
            upgrade: flags & 1 != 0,
            lab: flags & 2 != 0,
            list: input.string()?,
            stock: input.u32()? as i32,
        })
    }
}

const STORE: u8 = 1;
const UPGRADE: u8 = 2;
const LEVEL_UP: u8 = 3;
const PARTY_SELECTION: u8 = 4;
const DEATH: u8 = 5;
const MESSAGE_BOX: u8 = 6;
const MOVIE: u8 = 7;
const GALAXY_MAP: u8 = 8;
/// A galaxy map's planet byte when it opens on none (no `planetary.2da`
/// has that many rows).
const NO_PLANET: u8 = u8::MAX;
/// The most sites that a galaxy map shows. Their count is one byte.
const MOST_SITES: usize = u8::MAX as usize;
const END: u8 = 9;
const CREDITS: u8 = 10;
const PAZAAK: u8 = 11;
const WORKBENCH: u8 = 12;
const TUTORIAL: u8 = 13;
const DATAPAD: u8 = 14;
const SWOOP_UPGRADE: u8 = 15;
const DEBUG_TERMINAL: u8 = 16;
const OF_MOD: u8 = 17;

/// The most companions a party selection screen shows (KOTOR 2's twelve;
/// KOTOR 1 has nine).
pub const NPCS: usize = 12;

/// The party table as a party selection screen shows it, by `NPC_*`
/// number (bit n: NPC n): each available companion's template, those the
/// player may not pick (`SetNPCSelectability`), those in the party, those
/// the screen's script puts in whatever is picked, and whether a script
/// showed it (`open`). `cancel` is whether the player may back out of it:
/// always from the screen opened in play, from a script's only when the
/// script allowed it (TSL's `nAllowCancel`). `refusal` says why the screen
/// opened in play may not change the party (none: it may). `worn`: what
/// each companion the table has a creature of wears in its body slot now
/// (an item template; `None`, nothing), which its 3D view is dressed in, as
/// KOTOR's screen shows the creature the table keeps; one never made
/// (absent) wears its template's. `good_evil` is the alignment (0 dark to
/// 100 light) of each companion the table has a creature of, as that
/// creature has it now. The screen's portrait and the cloud behind its 3D
/// view follow it. A companion never made (absent) shows its template's.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Roster {
    pub available: BTreeMap<u8, String>,
    pub worn: BTreeMap<u8, Option<String>>,
    pub good_evil: BTreeMap<u8, u8>,
    pub unselectable: u16,
    pub members: u16,
    pub forced: u16,
    pub open: bool,
    pub cancel: bool,
    pub refusal: Option<Refusal>,
}

/// Why the party selection screen a player opened in play may not change
/// the party (`script::party_refusal`). Both executables refuse in an
/// unescapable area (the ARE's `Unescapable`, or `SetAreaUnescapable`).
/// KOTOR 2's also refuses in combat and while one of the party is
/// unconscious. KOTOR 1's map page also refuses while a party member
/// stands far from the leader (`Apart`) and while a hostile creature sees
/// one of the party (`Foes`). Each reason has its own line in the game's
/// talk table. `LookOnly` is a co-op guest's screen, which only shows the
/// table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    LookOnly,
    Unescapable,
    Combat,
    Unconscious,
    Apart,
    Foes,
}

impl Refusal {
    const ALL: [Refusal; 6] = [
        Refusal::LookOnly,
        Refusal::Unescapable,
        Refusal::Combat,
        Refusal::Unconscious,
        Refusal::Apart,
        Refusal::Foes,
    ];

    /// Its number in the screen's flags byte (0 is none).
    fn code(self) -> u8 {
        Refusal::ALL
            .iter()
            .position(|refusal| *refusal == self)
            .map_or(0, |at| at as u8 + 1)
    }

    fn of(code: u8) -> Option<Refusal> {
        Refusal::ALL.get(usize::from(code.checked_sub(1)?)).copied()
    }
}

/// The flags byte's bits: a script showed the screen, the player may back
/// out of it; the refusal's number above them.
const ROSTER_OPEN: u8 = 1;
const ROSTER_CANCEL: u8 = 2;
const ROSTER_REFUSAL_SHIFT: u8 = 2;

impl Roster {
    /// Whom the screen opens with picked, as KOTOR's executable sets it up:
    /// the forced companions alone when its script forces any, else the
    /// party as it stands. Taking the screen unchanged makes this party.
    pub fn opening(&self) -> Vec<u8> {
        let bits = if self.forced != 0 {
            self.forced
        } else {
            self.members
        };
        (0..NPCS)
            .filter(|npc| Roster::has(bits, *npc) && self.template(*npc).is_some())
            .filter_map(|npc| u8::try_from(npc).ok())
            .collect()
    }

    /// The picks that keep the party as it stands beside the forced: the
    /// forced first, then the members, two at most, as `Action::ChooseParty`
    /// carries them (`u8::MAX` for none). What a player who wants nobody
    /// to leave picks; the walkthrough harness closes a screen its route
    /// picks nothing on with them.
    pub fn keeping_party(&self) -> [u8; 2] {
        let mut picks = [u8::MAX; 2];
        let members = (0..NPCS)
            .filter(|npc| Roster::has(self.members, *npc) && !Roster::has(self.forced, *npc));
        let forced = (0..NPCS).filter(|npc| Roster::has(self.forced, *npc));
        let wanted = forced
            .chain(members)
            .filter(|npc| self.template(*npc).is_some())
            .filter_map(|npc| u8::try_from(npc).ok());
        for (pick, npc) in picks.iter_mut().zip(wanted) {
            *pick = npc;
        }
        picks
    }

    /// `npc`'s template, when it is available.
    pub fn template(&self, npc: usize) -> Option<&str> {
        self.available
            .get(&u8::try_from(npc).ok()?)
            .map(String::as_str)
    }

    /// What `npc` wears in its body slot, when the table has a creature of
    /// it (`Some(None)`: nothing); `None` for one never made.
    pub fn worn(&self, npc: usize) -> Option<Option<&str>> {
        self.worn
            .get(&u8::try_from(npc).ok()?)
            .map(Option::as_deref)
    }

    /// `npc`'s alignment (0 dark to 100 light) as its creature has it now,
    /// when the table has a creature of it; `None` for one never made.
    pub fn good_evil(&self, npc: usize) -> Option<u8> {
        self.good_evil.get(&u8::try_from(npc).ok()?).copied()
    }

    /// Whether `npc` is in `bits` (`unselectable`, `members`, `forced`).
    pub fn has(bits: u16, npc: usize) -> bool {
        u32::try_from(npc)
            .ok()
            .and_then(|npc| bits.checked_shr(npc))
            .is_some_and(|bits| bits & 1 == 1)
    }

    /// The bits of `npcs` (those past `NPCS` left out).
    pub fn bits(npcs: impl IntoIterator<Item = u8>) -> u16 {
        npcs.into_iter()
            .filter_map(|npc| 1u16.checked_shl(u32::from(npc)))
            .fold(0, |bits, bit| bits | bit)
    }

    fn encode(&self, out: &mut Writer) {
        let available: Vec<_> = self
            .available
            .iter()
            .filter(|(npc, _)| usize::from(**npc) < NPCS)
            .collect();
        out.u8(available.len() as u8);
        for (npc, template) in available {
            out.u8(*npc);
            out.string(template);
        }
        out.u16(self.unselectable);
        out.u16(self.members);
        out.u16(self.forced);
        let open = if self.open { ROSTER_OPEN } else { 0 };
        let cancel = if self.cancel { ROSTER_CANCEL } else { 0 };
        let refusal = self.refusal.map_or(0, Refusal::code) << ROSTER_REFUSAL_SHIFT;
        out.u8(open | cancel | refusal);
        let worn: Vec<_> = self
            .worn
            .iter()
            .filter(|(npc, _)| usize::from(**npc) < NPCS)
            .collect();
        out.u8(worn.len() as u8);
        for (npc, armour) in worn {
            out.u8(*npc);
            out.u8(u8::from(armour.is_some()));
            out.string(armour.as_deref().unwrap_or(""));
        }
        let good_evil: Vec<_> = self
            .good_evil
            .iter()
            .filter(|(npc, _)| usize::from(**npc) < NPCS)
            .collect();
        out.u8(good_evil.len() as u8);
        for (npc, alignment) in good_evil {
            out.u8(*npc);
            out.u8(*alignment);
        }
    }

    fn decode(input: &mut Reader) -> Result<Roster, DecodeError> {
        let mut roster = Roster::default();
        for _ in 0..input.u8()? {
            let npc = input.u8()?;
            roster.available.insert(npc, input.string()?);
        }
        roster.unselectable = input.u16()?;
        roster.members = input.u16()?;
        roster.forced = input.u16()?;
        let flags = input.u8()?;
        roster.open = flags & ROSTER_OPEN != 0;
        roster.cancel = flags & ROSTER_CANCEL != 0;
        roster.refusal = Refusal::of(flags >> ROSTER_REFUSAL_SHIFT);
        for _ in 0..input.u8()? {
            let npc = input.u8()?;
            let some = input.u8()? != 0;
            let armour = input.string()?;
            roster.worn.insert(npc, some.then_some(armour));
        }
        for _ in 0..input.u8()? {
            let npc = input.u8()?;
            roster.good_evil.insert(npc, input.u8()?);
        }
        Ok(roster)
    }
}

/// A resref as 16 bytes: lowercase, cut to 16, padded with zeros.
fn padded(name: &str) -> [u8; 16] {
    let mut padded = [0; 16];
    for (to, from) in padded.iter_mut().zip(name.to_ascii_lowercase().bytes()) {
        *to = from;
    }
    padded
}

/// TSL's two endings, the light side's and the dark side's: the movie that
/// closes each (`a_playgoodmovie`, `a_playbadmovie`) ends in the credits
/// (MalMov12 and MalMov14, six minutes each, `Credits.bik`'s roll after
/// their first half minute), and queueing one counts the game complete
/// (`CClientExoApp::AddMovieToMovieQueue` calls `OnGameComplete` for these
/// two names).
pub const ENDING_MOVIES: [&str; 2] = ["malmov12", "malmov14"];

/// A resref `padded` made.
fn unpadded(name: &[u8; 16]) -> String {
    let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
    String::from_utf8_lossy(&name[..end]).into_owned()
}

impl Screen {
    /// A movie by resref (cut to 16 bytes, lowercase), alone and
    /// skippable.
    pub fn movie(name: &str) -> Screen {
        Screen::queued_movie(name, true, 0)
    }

    /// A movie of queue run `run`, skippable or not (`PlayMovieQueue`).
    pub fn queued_movie(name: &str, skippable: bool, run: u16) -> Screen {
        Screen::Movie {
            name: padded(name),
            skippable,
            run,
        }
    }

    /// Whether the end credits roll on this screen: K1's
    /// `StartCreditSequence`, or one of TSL's ending movies, whose last
    /// 326 s are `Credits.bik`'s roll (no TSL script starts the credit
    /// sequence; its executable's `EndGame` goes to the main menu).
    pub fn rolls_credits(&self) -> bool {
        match self {
            Screen::Credits => true,
            Screen::Movie { name, .. } => {
                let name = unpadded(name);
                ENDING_MOVIES
                    .iter()
                    .any(|ending| ending.eq_ignore_ascii_case(&name))
            }
            _ => false,
        }
    }

    /// A movie screen's resref.
    pub fn movie_name(&self) -> Option<String> {
        match self {
            Screen::Movie { name, .. } => Some(unpadded(name)),
            _ => None,
        }
    }

    /// A galaxy map's planet `row` is in `bits` (its `available` or
    /// `selectable`).
    pub fn has_planet(bits: u32, row: usize) -> bool {
        u32::try_from(row)
            .ok()
            .and_then(|row| bits.checked_shr(row))
            .is_some_and(|bits| bits & 1 == 1)
    }

    /// The screen as bytes of its own (the network's message).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        match *self {
            Screen::Store {
                store,
                markup,
                markdown,
            } => {
                out.u8(STORE);
                out.u32(store);
                out.u32(markup as u32);
                out.u32(markdown as u32);
            }
            Screen::Upgrade { item } => {
                out.u8(UPGRADE);
                out.u8(u8::from(item.is_some()));
                out.u32(item.unwrap_or(0));
            }
            Screen::LevelUp => out.u8(LEVEL_UP),
            Screen::PartySelection(ref roster) => {
                out.u8(PARTY_SELECTION);
                roster.encode(&mut out);
            }
            Screen::Death => out.u8(DEATH),
            Screen::OfMod(ref news) => {
                out.u8(OF_MOD);
                news.encode(&mut out);
            }
            Screen::MessageBox { strref } => {
                out.u8(MESSAGE_BOX);
                out.u32(strref as u32);
            }
            Screen::Movie {
                name,
                skippable,
                run,
            } => {
                out.u8(MOVIE);
                out.bytes(&name);
                out.u8(u8::from(skippable));
                out.u16(run);
            }
            Screen::Tutorial { row } => {
                out.u8(TUTORIAL);
                out.u8(row);
            }
            Screen::Datapad { ref template } => {
                out.u8(DATAPAD);
                out.string(template);
            }
            Screen::GalaxyMap {
                planet,
                available,
                selectable,
                ref sites,
            } => {
                out.u8(GALAXY_MAP);
                out.u8(planet.unwrap_or(NO_PLANET));
                out.u32(available);
                out.u32(selectable);
                let sites = &sites[..sites.len().min(MOST_SITES)];
                out.u8(sites.len() as u8);
                for site in sites {
                    site.encode(&mut out);
                }
            }
            Screen::End => out.u8(END),
            Screen::Credits => out.u8(CREDITS),
            Screen::Pazaak => out.u8(PAZAAK),
            Screen::SwoopUpgrade => out.u8(SWOOP_UPGRADE),
            Screen::DebugTerminal => out.u8(DEBUG_TERMINAL),
            Screen::Workbench(ref bench) => {
                out.u8(WORKBENCH);
                bench.encode(&mut out);
            }
        }
        out.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Screen, DecodeError> {
        let mut input = Reader::new("screen", bytes);
        let at = input.at();
        let screen = match input.u8()? {
            STORE => Screen::Store {
                store: input.u32()?,
                markup: input.u32()? as i32,
                markdown: input.u32()? as i32,
            },
            UPGRADE => {
                let at = input.at();
                let some = input.u8()?;
                let item = input.u32()?;
                match (some, item) {
                    (0, 0) => Screen::Upgrade { item: None },
                    (1, item) => Screen::Upgrade { item: Some(item) },
                    _ => return Err(input.invalid("upgrade item", at)),
                }
            }
            LEVEL_UP => Screen::LevelUp,
            PARTY_SELECTION => Screen::PartySelection(Roster::decode(&mut input)?),
            DEATH => Screen::Death,
            MESSAGE_BOX => Screen::MessageBox {
                strref: input.u32()? as i32,
            },
            MOVIE => {
                let mut name = [0; 16];
                for byte in &mut name {
                    *byte = input.u8()?;
                }
                Screen::Movie {
                    name,
                    skippable: input.u8()? != 0,
                    run: input.u16()?,
                }
            }
            TUTORIAL => Screen::Tutorial { row: input.u8()? },
            SWOOP_UPGRADE => Screen::SwoopUpgrade,
            DEBUG_TERMINAL => Screen::DebugTerminal,
            OF_MOD => Screen::OfMod(ModScreen::decode(&mut input)?),
            DATAPAD => Screen::Datapad {
                template: input.string()?,
            },
            END => Screen::End,
            CREDITS => Screen::Credits,
            PAZAAK => Screen::Pazaak,
            WORKBENCH => Screen::Workbench(Bench::decode(&mut input)?),
            GALAXY_MAP => Screen::GalaxyMap {
                planet: Some(input.u8()?).filter(|planet| *planet != NO_PLANET),
                available: input.u32()?,
                selectable: input.u32()?,
                sites: {
                    let count = input.u8()?;
                    (0..count)
                        .map(|_| InternId::decode(&mut input))
                        .collect::<Result<_, _>>()?
                },
            },
            _ => return Err(input.invalid("screen", at)),
        };
        input.finish()?;
        Ok(screen)
    }
}

/// What a sound's resref is when it names the object's own locked sound
/// (its sound set's `Locked`, `placeableobjsnds.2da`), which the views
/// know and the sim does not: no resref holds `*`.
pub const LOCKED_SOUND: &str = "*locked";

/// What a sound's resref starts with when it names a line of the object's
/// own sound set (the line's number follows: `*ssf22`), which the views
/// know and the sim does not.
pub const SOUND_SET_LINE: &str = "*ssf";

/// A sound a script plays (`PlaySound`): its resref, at the object that
/// played it (a script object id; the module or the area: nowhere, heard
/// alike everywhere); or the engine's (`LOCKED_SOUND`, a sound set's line).
/// Views play it once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub object: u32,
    pub name: [u8; 16],
}

impl Sound {
    pub fn new(object: u32, name: &str) -> Sound {
        Sound {
            object,
            name: padded(name),
        }
    }

    /// Line `slot` of `object`'s sound set (`SOUND_SET_LINE`), said by it.
    pub fn line(object: u32, slot: usize) -> Sound {
        Sound::new(object, &format!("{SOUND_SET_LINE}{slot}"))
    }

    /// Its resref.
    pub fn resref(&self) -> String {
        unpadded(&self.name)
    }

    /// The line of its object's sound set it names (`line`), if it names
    /// one.
    pub fn sound_set_line(&self) -> Option<usize> {
        self.resref().strip_prefix(SOUND_SET_LINE)?.parse().ok()
    }

    /// The sound as bytes of its own (the network's message).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.u32(self.object);
        out.bytes(&self.name);
        out.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Sound, DecodeError> {
        let mut input = Reader::new("sound", bytes);
        let object = input.u32()?;
        let mut name = [0; 16];
        for byte in &mut name {
            *byte = input.u8()?;
        }
        input.finish()?;
        Ok(Sound { object, name })
    }
}

/// A mine went off (`world::traps::explode`). Both games mark such a mine
/// as exploded when they take it away. Each player's side then plays the
/// `explosionsound` of the mine's `traps.2da` row at the mine, and the
/// `activate` clip of the row's model. Views do that once from this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Explosion {
    /// The mine, a script object id.
    pub mine: u32,
    /// The mine's `traps.2da` row.
    pub row: u8,
    /// Where the mine stood (metres), each axis as an `f32`'s bits.
    at: [u32; 3],
}

impl sim_core::Rebase for Explosion {
    fn rebase(&mut self, way: sim_core::RigidXform) {
        self.at = way.apply_metres(self.at()).map(f32::to_bits);
    }
}

impl Explosion {
    pub fn new(mine: u32, row: u8, at: [f32; 3]) -> Explosion {
        Explosion {
            mine,
            row,
            at: at.map(f32::to_bits),
        }
    }

    /// Where the mine stood (metres).
    pub fn at(&self) -> [f32; 3] {
        self.at.map(f32::from_bits)
    }

    /// The explosion as bytes of its own (the network's message).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.u32(self.mine);
        out.u8(self.row);
        for axis in self.at {
            out.u32(axis);
        }
        out.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Explosion, DecodeError> {
        let mut input = Reader::new("explosion", bytes);
        let mine = input.u32()?;
        let row = input.u8()?;
        let at = [input.u32()?, input.u32()?, input.u32()?];
        input.finish()?;
        Ok(Explosion { mine, row, at })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The item (a template) was gone: taken this step by `by`, or before.
    Gone {
        item: String,
        by: Option<Seat>,
    },
    /// Not open by this seat, or not a container.
    NotOpen,
    /// The player is down or too far away.
    OutOfReach,
    /// Nothing was left to take.
    Empty,
    /// Not trading with that store (`Action::Buy`, `Sell`).
    NoTrade,
    /// The store does not sell that, or does not buy it (it does not buy
    /// at all, the party does not carry it, or it is a plot item).
    NotForSale,
    /// The party's gold does not reach the price.
    CannotAfford,
    /// The party carries no such item, or it does not fit that slot.
    CannotEquip,
    /// That party member is not this seat's to dress: another seat plays
    /// it (`by`), or nobody does and only the host dresses it (I30 P14).
    NotYours {
        by: Option<Seat>,
    },
    /// A script's words to the player (`SendMessageToPC`).
    Said(String),
    /// The party gained XP (lost, if negative).
    Experience(i32),
    /// The level asked for could not be taken, and why (its picks were not
    /// the level's, or the XP was short).
    LevelRefused(LevelRefusal),
    Show(Screen),
    /// A sound a script played, for every player.
    Sound(Sound),
    /// A line of the game's own feedback, by talk-table strref
    /// (`crate::locks::lines`).
    Line(u32),
    /// A line of the game's own feedback whose `<CUSTOM0>` is a count
    /// (TSL's "Acquired 5 Components.", `script::workbench`).
    Count {
        line: u32,
        count: i32,
    },
    /// A skill check (the game's line 1406): what was tried (a talk-table
    /// strref: Security, Disable Mine, Recover Mine, Set Mine), the d20
    /// rolled (`None`: out of combat, taking 20), the skill's total with
    /// its bonuses, the DC.
    Check {
        skill: u32,
        roll: Option<u8>,
        total: i16,
        dc: u8,
        success: bool,
    },
    /// A saving throw to break free of a hold (the game's line 1408): the
    /// save's name (a talk-table strref), the d20 rolled, the save's total
    /// with its bonuses, the DC, and whether it broke free.
    Save {
        save: u32,
        roll: u8,
        total: i16,
        dc: i16,
        success: bool,
    },
    /// The party detected a trap: its `traps.2da` name (a strref).
    TrapSeen {
        name: u32,
    },
    /// A mine set on a door blasted its lock (TSL's line 128535): the sum,
    /// the setter's Demolitions, the mine's strength, the lock's DC
    /// (`traps::blasts`).
    Blast {
        sum: i16,
        demolitions: i16,
        strength: u8,
        dc: u8,
        success: bool,
    },
    /// A mine went off, for every player to see and hear.
    Explosion(Explosion),
    /// Refused: the party is in combat (a break, a walk into an exit, a
    /// forced move: KOTOR's "enemies nearby").
    InCombat,
    // Retired in Phase D: `NotYourBreak` (any seat may resume any pause).
    /// Only seat 0 forces a ready check, once it has stood
    /// `party::FORCE_AFTER_MS`.
    CannotForce,
    /// Not revived (`Action::Revive`): it is not a downed party member, or
    /// another player revives it.
    CannotRevive,
    /// Not used (`Action::UseItem`): no such item, none of its uses left,
    /// not for this character, or not on that target.
    CannotUse,
    /// The player's ship cannot travel there now (`Action::OrderTravel`).
    CannotTravel(crate::travel::Refusal),
    /// The seat or the dock port is only for members of a faction, and the character is none or
    /// has a lower rank than it needs.
    NotAMember,
    /// The ship is at a port of a station that the story of the game keeps shut now.
    PortShut,
    /// A mod has shut the port between the craft and the other side, so nobody gets through.
    PortLocked,
    /// The ship is on its way between space and an area. Nobody leaves it in an escape pod or
    /// without one, because they would stay behind where no other ship can come.
    StaysAboard,
    /// The vehicle is not at a station with a workshop, so nobody can change its parts
    /// (`CraftOrder::Part`).
    NoWorkshop,
    /// The time cannot be skipped now (`Action::SkipTime`).
    CannotWait,
    /// The player of `by` wants to rest or wait. The clock goes on as soon as the host and
    /// somebody in each of the players' areas want it too.
    WantsToWait {
        by: Seat,
        seconds: u32,
    },
    /// Not fitted or taken out (`Action::Fit`, `Unfit`): the item does not
    /// take that upgrade, its kind is full, or the upgrade is not there.
    CannotUpgrade,
    /// `DoSinglePlayerAutoSave`: the game is to autosave now (the
    /// executable's `SetAutoSavePending`), told to the host alone.
    AutoSave,
    /// `SetMusicVolume`: the music plays at this volume (0 to 1, an `f32`'s
    /// bits) from now on, until the settings set it again: both
    /// executables set the sound system's music volume, which no save
    /// keeps. Told to the host alone, whose sound the executables set.
    MusicVolume(u32),
    /// Why the seat's cheat order was refused (`world::cheats`), told to
    /// that seat's player. An order carried out sends no notice.
    Cheat(CheatOutcome),
    /// A discrete event emitted by a sim mod hook for client-side view mods
    /// (Phase 3.1a).
    Mod(ModNotice),
}

impl Notice {
    /// `SetMusicVolume`'s volume, clamped to 0 to 1 as both executables
    /// clamp it (`maxss` with 0, then `minss` with 1: NaN comes out 1).
    pub fn music_volume(volume: f32) -> Notice {
        let volume = if 0.0 > volume { 0.0 } else { volume };
        let volume = if volume < 1.0 { volume } else { 1.0 };
        Notice::MusicVolume(volume.to_bits())
    }
}

/// The notices since the last `SimWorld::take_notices`, by seat.
#[derive(Resource, Default)]
pub struct Notices(pub Vec<(Seat, Notice)>);
