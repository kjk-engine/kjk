//! The co-op lobby's state and its rules, decided on the host. Nothing here
//! reads a file or the network. The host's game applies each guest's
//! request and its own player's choices here, and sends the result to every
//! guest.
//!
//! The lobby has four slots. Slot 0 is the host. Slots 1 to 3 are guests.
//! Exactly one player plays the story's character (`Playing::Hero`). That is
//! the save's main character, or the character the story makes the player
//! play in a part of the story with a switched character, such as KOTOR 2
//! played as T3-M4 alone. The host plays it when the lobby opens. In a
//! lobby of companions alone, any other player can take it, but only by
//! swapping characters with the player who has it, so the story always has
//! a player. In a lobby of the players' own characters (`Lobby::multi_pc`)
//! only the host plays it: no guest can take it, and the host cannot hand
//! it over. Every other player plays a character of their own, a companion
//! or, when the party has no companion left for them, a remote droid. The
//! party has two companion places beside the main character. A companion
//! that the story requires is always in the party. When no player chooses
//! it, the game controls it. The host can put other companions in a free
//! place, and the game controls them too.
//!
//! Every player has a lasting id (`Slot::player`), which their game sends
//! when it joins. A saved character of a player's own (`LobbyPc::player`)
//! is offered to that player, whatever their name and whatever slot they
//! are in. Two players with the same name are two players.
//!
//! A slot is not a simulation seat. When the game starts, the slot that
//! plays the story's character sits in the first seat, whose player answers
//! the story's dialogue, and the other players sit in the seats after it
//! (`Lobby::seats`).

use sim::script::party_choice::Choice;

pub use collision_odyssey::Collision;
pub use sim::combat::passive::Game;

/// The lobby's player slots. Slot 0 is the host.
pub const SLOTS: usize = 4;
/// The most guests' own characters a session keeps: one for each guest
/// slot (`sim::PcEntry::slot`, 1 to 3).
pub const MOST_GUEST_PCS: usize = SLOTS - 1;
/// The companion places beside the main character.
pub const COMPANION_PLACES: usize = 2;

/// The seats a session has when every guest plays a body of their own from
/// the start (the duel floor, the course): two, so none stands idle.
pub const AVATAR_SEATS: u8 = 2;
/// The seats a session of companions has: the main character and a player
/// for each companion place, KOTOR's party of three.
pub const COMPANION_SEATS: u8 = 1 + COMPANION_PLACES as u8;
/// The seats a session started from the lobby has: one for each lobby
/// slot. In a lobby of companions alone, a player the party has no
/// companion for flies a remote droid.
pub const LOBBY_SEATS: u8 = SLOTS as u8;
/// The seats a session of the players' own characters has: one for each
/// lobby slot.
pub const PARTY_PC_SEATS: u8 = LOBBY_SEATS;

/// The seats a session has for what its guests play (`sim::Guests`),
/// unless the host asks for another number.
pub fn seats_for(guests: sim::Guests) -> u8 {
    match guests {
        sim::Guests::Avatars => AVATAR_SEATS,
        sim::Guests::Companions => COMPANION_SEATS,
        sim::Guests::PartyPcs => PARTY_PC_SEATS,
    }
}

/// A recruited companion as the lobby shows it. `name` and `class` are game
/// text, kept in the game's code page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Companion {
    pub npc: u8,
    pub name: Vec<u8>,
    pub portrait: String,
    pub class: Vec<u8>,
    pub level: u8,
    pub choice: Choice,
}

/// The save the lobby is about to play. `saved` is when it was saved, in
/// seconds since 1970. The `hero` fields describe the story's character:
/// the main character by the name the player gave it in character creation,
/// or, in a part of the story with a switched character, that character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub save: Vec<u8>,
    pub area: Vec<u8>,
    pub game: Game,
    pub saved: u64,
    pub hero: Vec<u8>,
    pub hero_class: Vec<u8>,
    pub hero_level: u8,
    pub hero_portrait: String,
}

/// A custom character created inside the lobby before starting (or for
/// mid-game drop-in via `Pick::NewPc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbyCharacter {
    pub class: u8,
    pub female: bool,
    pub portrait: String,
    pub abilities: [u8; 6],
    pub skills: [u8; 8],
    pub name: String,
    pub feats: Vec<u16>,
    pub class_name: Vec<u8>,
}

/// A guest's character kept in the loaded save (`Snapshot::pc_roster`,
/// `slot > 0`). Its own player takes it back in the lobby. A player whose
/// character is not here may borrow one whose player is not in the lobby.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbyPc {
    pub slot: u8,
    pub name: Vec<u8>,
    pub class: Vec<u8>,
    pub level: u8,
    pub portrait: String,
    /// Its player's name as the save last saw it.
    pub owner: String,
    /// Its player's lasting id (`PcEntry::player`).
    pub player: sim::PlayerId,
}

/// Why the host may not start the game yet (`Lobby::not_ready`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotReady {
    /// The player in this slot is making a character.
    Creating(usize),
    /// The host has not made the main character of the new game yet.
    NoMainCharacter,
    /// A guest plays the story's character in a lobby of the players' own
    /// characters, where only the host may.
    HeroNotHost,
    /// The guest in this slot chose a new character of their own and has
    /// not made it yet.
    NothingToPlay(usize),
    /// The guest in this slot chose a new character, but the saved
    /// characters and the new ones fill every place for one.
    NoRoom(usize),
}

impl std::fmt::Display for NotReady {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotReady::Creating(slot) => write!(out, "Player {} is making a character.", slot + 1),
            NotReady::NoMainCharacter => write!(out, "Make the main character first."),
            NotReady::HeroNotHost => write!(out, "Only the host can play the main character."),
            NotReady::NothingToPlay(slot) => write!(
                out,
                "Player {} has not made a character or chosen a companion yet.",
                slot + 1
            ),
            NotReady::NoRoom(slot) => write!(
                out,
                "Player {} chose a new character, but all three places for the players' \
                 characters are taken. Retire a saved character to make room.",
                slot + 1
            ),
        }
    }
}

/// What a slot's player plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playing {
    /// The story's character (`Summary`'s hero), whose player sits in the
    /// first seat.
    Hero,
    /// The companion with this party number.
    Companion(u8),
    /// A remote droid, because the party has no companion for this player.
    Droid,
    /// Claiming an existing custom Co-PC from a loaded save (`PcSlot(slot)`).
    CustomPc(u8),
    /// Spawning a newly created Co-PC from `Slot::character`.
    NewPc,
}

/// What a player asks for in the lobby: the story's character, a companion,
/// an existing saved Co-PC, or a newly created Co-PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Hero,
    Companion(u8),
    CustomPc(u8),
    NewPc,
}

/// A player in the lobby. `name` is shown as the player's game sent it.
/// `player` is the player's lasting id (`net::wire::Credentials::player`;
/// none for the host, who plays the story's character). `delay_ms` is the
/// connection's round trip time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub name: String,
    pub player: sim::PlayerId,
    pub playing: Playing,
    pub ready: bool,
    pub delay_ms: u16,
    /// Client-only mod IDs reported by this player at join (display metadata).
    pub client_mods: Vec<String>,
    /// Whether this player has Jedi Academy installed (from join credentials).
    pub has_ja: bool,
    pub creating: bool,
    pub character: Option<LobbyCharacter>,
}

/// The whole lobby. `summary` is `None` while the host is choosing a save.
/// `with_party` lists the companions the host put in a free place; the game
/// controls them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lobby {
    pub summary: Option<Summary>,
    pub saber_rules: String,
    pub collision: Collision,
    /// Whether a reply a player takes is shown to the other players in the
    /// conversation before it runs ("Show chosen replies", on in a new
    /// lobby).
    pub show_replies: bool,
    /// Who may use the console's commands that change the game (the
    /// Cheats row, Host only in a new lobby).
    pub cheats: sim::cheats::Rule,
    /// Whether peers may use different client-only mods (`true` in co-op,
    /// `false` in PvP duels).
    pub allow_client_mods: bool,
    /// Whether this session uses Jedi Academy assets (`true`: Real-Time +
    /// Classic, requires JA on every peer; `false`: Classic KOTOR only,
    /// strictly JA-free on every peer).
    pub ja_assets: bool,
    pub companions: Vec<Companion>,
    pub with_party: Vec<u8>,
    pub pcs: Vec<LobbyPc>,
    pub is_new_game: bool,
    /// Whether the lobby is one of the players' own characters by the
    /// save's own flag (`sim::Snapshot::multi_pc`). A new game always is.
    /// It is set with the save (`set_multi_pc`) and never guessed from the
    /// characters the save lists.
    pub party_pcs: bool,
    pub slots: [Option<Slot>; SLOTS],
}

impl Lobby {
    /// A lobby with only its host, named `host`, and no save yet.
    pub fn new(host: String, saber_rules: String, collision: Collision) -> Lobby {
        Lobby {
            summary: None,
            saber_rules,
            collision,
            show_replies: true,
            cheats: sim::cheats::Rule::Host,
            allow_client_mods: true,
            ja_assets: true,
            companions: Vec::new(),
            with_party: Vec::new(),
            pcs: Vec::new(),
            is_new_game: false,
            party_pcs: false,
            slots: [
                Some(Slot {
                    name: host,
                    player: sim::PlayerId::NONE,
                    playing: Playing::Hero,
                    ready: true,
                    delay_ms: 0,
                    client_mods: Vec::new(),
                    has_ja: true,
                    creating: false,
                    character: None,
                }),
                None,
                None,
                None,
            ],
        }
    }

    fn companion(&self, npc: u8) -> Option<&Companion> {
        self.companions
            .iter()
            .find(|companion| companion.npc == npc)
    }

    /// The slot whose player plays `npc`.
    fn played_by(&self, npc: u8) -> Option<usize> {
        (0..SLOTS).find(|&slot| self.playing(slot) == Some(Playing::Companion(npc)))
    }

    /// What slot `slot` plays, when a player is in it.
    pub fn playing(&self, slot: usize) -> Option<Playing> {
        Some(self.slots.get(slot)?.as_ref()?.playing)
    }

    /// The slot whose player plays the story's character. The lobby keeps
    /// exactly one; slot 0 is named if a caller broke that.
    pub fn hero_slot(&self) -> usize {
        (0..SLOTS)
            .find(|&slot| self.playing(slot) == Some(Playing::Hero))
            .unwrap_or(0)
    }

    /// Makes sure exactly one player plays the story's character: when no
    /// slot does, the host plays it, and when more than one does, every one
    /// after the first flies a droid. Whether anything changed.
    pub fn keep_one_hero(&mut self) -> bool {
        let heroes: Vec<usize> = (0..SLOTS)
            .filter(|&slot| self.playing(slot) == Some(Playing::Hero))
            .collect();
        match heroes.as_slice() {
            [_] => false,
            [] => {
                self.set_playing(0, Playing::Hero);
                true
            }
            [_, rest @ ..] => {
                for &slot in rest {
                    self.set_playing(slot, Playing::Droid);
                }
                true
            }
        }
    }

    /// The companions that start in the party: each player's companion in
    /// slot order, then the required companions no player chose, then those
    /// the host put in a free place. Never more than `COMPANION_PLACES`.
    pub fn party(&self) -> Vec<u8> {
        let played = (0..SLOTS).filter_map(|slot| match self.playing(slot) {
            Some(Playing::Companion(npc)) => Some(npc),
            _ => None,
        });
        let required = (self.companions.iter())
            .filter(|companion| companion.choice == Choice::Required)
            .map(|companion| companion.npc);
        let mut party = Vec::new();
        for npc in played
            .chain(required)
            .chain(self.with_party.iter().copied())
        {
            if !party.contains(&npc) {
                party.push(npc);
            }
        }
        party.truncate(COMPANION_PLACES);
        party
    }

    /// How many companions the party would have if `npc` joined it and
    /// `leaving` left it.
    fn party_with(&self, npc: u8, leaving: Option<u8>) -> usize {
        let mut party = self.party();
        party.retain(|&member| Some(member) != leaving || self.required(member));
        if !party.contains(&npc) {
            party.push(npc);
        }
        party.len()
    }

    fn required(&self, npc: u8) -> bool {
        self.companion(npc)
            .is_some_and(|companion| companion.choice == Choice::Required)
    }

    /// The companion a new guest is given: a required companion no player
    /// plays, else one the host put in the party (the save's party by
    /// default), else any other companion that can be chosen while a place
    /// is free. `None` when none is left; the guest then flies a droid.
    fn default_companion(&self) -> Option<u8> {
        let free = |npc: &u8| {
            self.played_by(*npc).is_none()
                && self
                    .companion(*npc)
                    .is_some_and(|companion| companion.choice != Choice::Unavailable)
        };
        let required = (self.companions.iter())
            .filter(|companion| companion.choice == Choice::Required)
            .map(|companion| companion.npc);
        let in_party = self.with_party.iter().copied();
        if let Some(npc) = required.chain(in_party).find(free) {
            return Some(npc);
        }
        (self.companions.iter())
            .map(|companion| companion.npc)
            .filter(free)
            .find(|&npc| self.party_with(npc, None) <= COMPANION_PLACES)
    }

    /// Puts a guest named `name`, with lasting id `player`, in the first
    /// free guest slot, playing what `default_playing` gives them. The
    /// slot, or `None` when the lobby is full.
    pub fn join(&mut self, name: String, player: sim::PlayerId) -> Option<usize> {
        let slot = (1..SLOTS).find(|&slot| self.slots[slot].is_none())?;
        self.join_at(slot, name, player).then_some(slot)
    }

    /// The slot whose player claims saved Co-PC `pc_slot`.
    fn custom_pc_by(&self, pc_slot: u8) -> Option<usize> {
        (0..SLOTS).find(|&slot| self.playing(slot) == Some(Playing::CustomPc(pc_slot)))
    }

    /// Whether the lobby seats the players' own characters: the save is a
    /// multi-PC one by its own flag, or it is a new game (`party_pcs`), or a
    /// guest chose a saved character or a new one, which turns an older
    /// save into a multi-PC session.
    pub fn multi_pc(&self) -> bool {
        self.offers_own()
            || (0..SLOTS).any(|slot| {
                matches!(
                    self.playing(slot),
                    Some(Playing::CustomPc(_) | Playing::NewPc)
                )
            })
    }

    /// Whether every guest is offered a character of their own by default:
    /// in a new game, and on a save of a multi-PC session (`party_pcs`).
    fn offers_own(&self) -> bool {
        self.party_pcs
    }

    /// How many of the places for the guests' own characters are taken:
    /// one for each saved character the lobby lists, and one for each guest
    /// who chose a new character.
    fn places_taken(&self) -> usize {
        let new = (0..SLOTS).filter(|&slot| self.playing(slot) == Some(Playing::NewPc));
        self.pcs.len() + new.count()
    }

    /// Whether the guest in `slot` may choose a new character: they have no
    /// saved character of their own (a player owns at most one), and they
    /// chose a new one already or a place for one is free
    /// (`MOST_GUEST_PCS`).
    pub fn room_for_new(&self, slot: usize) -> bool {
        let player = (self.slots.get(slot).and_then(Option::as_ref))
            .map_or(sim::PlayerId::NONE, |place| place.player);
        let owns = !player.is_none() && self.pcs.iter().any(|pc| pc.player == player);
        !owns
            && (self.playing(slot) == Some(Playing::NewPc) || self.places_taken() < MOST_GUEST_PCS)
    }

    /// The saved character of `player` that no slot claims, if the lobby
    /// lists one.
    fn own_pc(&self, player: sim::PlayerId) -> Option<u8> {
        if player.is_none() {
            return None;
        }
        (self.pcs.iter())
            .find(|pc| pc.player == player && self.custom_pc_by(pc.slot).is_none())
            .map(|pc| pc.slot)
    }

    /// Whether the player whose saved character `pc` is sits in a slot
    /// other than `slot`: the character is then theirs to play.
    fn owner_elsewhere(&self, pc: &LobbyPc, slot: usize) -> bool {
        !pc.player.is_none()
            && (0..SLOTS).any(|other| {
                other != slot
                    && (self.slots[other].as_ref()).is_some_and(|place| place.player == pc.player)
            })
    }

    /// What a guest with lasting id `player` plays when nobody chose for
    /// them. This is the lobby's one rule for a default. A guest whose
    /// character the save has plays it. Otherwise, in a new game or on a
    /// save of a multi-PC session, the guest makes a new character while a
    /// place for one is free (`room_for_new`), and the game cannot start
    /// until they have made it (`can_start`). Otherwise the guest plays the
    /// default companion, or flies a droid when no companion is left.
    fn default_playing(&mut self, player: sim::PlayerId) -> Playing {
        if let Some(pc_slot) = self.own_pc(player) {
            Playing::CustomPc(pc_slot)
        } else if self.offers_own() && self.places_taken() < MOST_GUEST_PCS {
            Playing::NewPc
        } else {
            self.take_default()
        }
    }

    /// Puts a guest named `name`, with lasting id `player`, in guest slot
    /// `slot`, which the host's network gave the connection, playing what
    /// `default_playing` gives them. Whether the slot was free.
    pub fn join_at(&mut self, slot: usize, name: String, player: sim::PlayerId) -> bool {
        self.join_at_with_mods(slot, name, player, Vec::new())
    }

    /// Like [`Self::join_at`], recording the guest's client-only mod IDs.
    pub fn join_at_with_mods(
        &mut self,
        slot: usize,
        name: String,
        player: sim::PlayerId,
        client_mods: Vec<String>,
    ) -> bool {
        self.join_at_with_peer(slot, name, player, client_mods, true)
    }

    /// Like [`Self::join_at_with_mods`], also recording whether the guest has
    /// Jedi Academy installed. A saved character of the guest's that another
    /// player borrowed while they were away goes back to them, and the
    /// borrower plays their own default (`default_playing`), not ready.
    pub fn join_at_with_peer(
        &mut self,
        slot: usize,
        name: String,
        player: sim::PlayerId,
        client_mods: Vec<String>,
        has_ja: bool,
    ) -> bool {
        if slot == 0 || self.slots.get(slot).is_none_or(Option::is_some) {
            return false;
        }
        let borrower = (self.pcs.iter())
            .find(|pc| !player.is_none() && pc.player == player)
            .and_then(|pc| self.custom_pc_by(pc.slot));
        if let Some(borrower) = borrower {
            self.set_playing(borrower, Playing::Droid);
        }
        let playing = self.default_playing(player);
        self.slots[slot] = Some(Slot {
            name,
            player,
            playing,
            ready: false,
            delay_ms: 0,
            client_mods,
            has_ja,
            creating: false,
            character: None,
        });
        if let Some(borrower) = borrower {
            let theirs =
                (self.slots[borrower].as_ref()).map_or(sim::PlayerId::NONE, |place| place.player);
            let playing = self.default_playing(theirs);
            if let Some(place) = self.slots[borrower].as_mut() {
                place.playing = playing;
                place.ready = false;
            }
        }
        true
    }

    /// Names of occupied lobby slots whose player does not have Jedi Academy
    /// installed.
    pub fn missing_ja_players(&self) -> Vec<String> {
        self.slots
            .iter()
            .flatten()
            .filter(|slot| !slot.has_ja)
            .map(|slot| slot.name.clone())
            .collect()
    }

    /// Updates the client-only mod IDs displayed for `slot`.
    pub fn set_client_mods(&mut self, slot: usize, client_mods: Vec<String>) {
        if let Some(Some(place)) = self.slots.get_mut(slot) {
            place.client_mods = client_mods;
        }
    }

    /// The default companion for a new guest, taken out of the host's
    /// places.
    fn take_default(&mut self) -> Playing {
        match self.default_companion() {
            Some(npc) => {
                self.with_party.retain(|&held| held != npc);
                Playing::Companion(npc)
            }
            None => Playing::Droid,
        }
    }

    /// The guest in slot `slot` left. Their companion stays in the party
    /// only if the story requires it. When they played the story's
    /// character, the host plays it again, and the companion the host had
    /// becomes free.
    pub fn leave(&mut self, slot: usize) {
        if slot == 0 || slot >= SLOTS {
            return;
        }
        let hero = self.playing(slot) == Some(Playing::Hero);
        self.slots[slot] = None;
        if hero {
            self.set_playing(0, Playing::Hero);
        }
    }

    /// The player in slot `slot` asks for `pick`. Whether the choice was
    /// made.
    ///
    /// The story's character is only ever swapped: the player who asks for
    /// it gets it when `swap` says they asked to swap, and the player who
    /// had it gets what the asking player had (a companion or a droid). In
    /// a lobby of the players' own characters (`multi_pc`) the host keeps
    /// it: a guest's request is refused, and so is any swap that would hand
    /// it, or a player's own character, to another player.
    ///
    /// A saved character is taken by its own player, or borrowed by a
    /// player while its own player is not in the lobby (it goes back when
    /// they join, `join_at_with_peer`). It is refused while
    /// another player claims it, and to the player of the story's
    /// character. A new character of a guest's own is refused while a guest
    /// plays the story's character, and while the saved characters and the
    /// new ones fill every place for one (`room_for_new`).
    ///
    /// A companion nobody plays is taken, and the player's old companion
    /// becomes free. A companion another player plays is swapped with that
    /// player, but only when `swap` says the player asked for a swap. A
    /// request for a companion the player saw as free is refused when
    /// another player took it first. The player of the story's character
    /// can give it up only by such a swap, so a free companion is refused
    /// to them. Refused too: an empty slot, a companion the lobby does not
    /// list, one the story made unavailable, and a choice that would put a
    /// third companion in the party.
    pub fn choose(&mut self, slot: usize, pick: Pick, swap: bool) -> bool {
        let Some(own) = self.playing(slot) else {
            return false;
        };
        let before = self.slots.clone();
        let multi = self.multi_pc();
        let npc = match pick {
            Pick::Hero if own == Playing::Hero => return true,
            Pick::Hero if !swap || multi => return false,
            Pick::Hero => {
                self.set_playing(self.hero_slot(), own);
                self.set_playing(slot, Playing::Hero);
                self.unready_changed(&before);
                return true;
            }
            Pick::CustomPc(pc_slot) => {
                let Some(pc) = self.pcs.iter().find(|pc| pc.slot == pc_slot) else {
                    return false;
                };
                if own == Playing::CustomPc(pc_slot) {
                    return true;
                }
                if own == Playing::Hero
                    || self.custom_pc_by(pc_slot).is_some()
                    || self.owner_elsewhere(pc, slot)
                {
                    return false;
                }
                self.set_playing(slot, Playing::CustomPc(pc_slot));
                self.unready_changed(&before);
                return true;
            }
            Pick::NewPc => {
                if slot == 0
                    || own == Playing::Hero
                    || self.hero_slot() != 0
                    || !self.room_for_new(slot)
                {
                    return false;
                }
                if own == Playing::NewPc {
                    return true;
                }
                self.set_playing(slot, Playing::NewPc);
                self.unready_changed(&before);
                return true;
            }
            Pick::Companion(npc) => npc,
        };
        if self
            .companion(npc)
            .is_none_or(|companion| companion.choice == Choice::Unavailable)
        {
            return false;
        }
        if own == Playing::Companion(npc) {
            return true;
        }
        match self.played_by(npc) {
            // In a lobby of the players' own characters a swap hands over
            // only a companion or a droid.
            Some(_) if multi && !matches!(own, Playing::Companion(_) | Playing::Droid) => {
                return false;
            }
            Some(other) if swap => self.set_playing(other, own),
            Some(_) => return false,
            None if own == Playing::Hero => return false,
            None => {
                let leaving = match own {
                    Playing::Companion(old) => Some(old),
                    _ => None,
                };
                if self.party_with(npc, leaving) > COMPANION_PLACES {
                    return false;
                }
                self.with_party.retain(|&held| held != npc);
            }
        }
        self.set_playing(slot, Playing::Companion(npc));
        self.unready_changed(&before);
        true
    }

    fn set_playing(&mut self, slot: usize, playing: Playing) {
        if let Some(Some(place)) = self.slots.get_mut(slot) {
            place.playing = playing;
        }
    }

    /// Clears the Ready mark of every slot whose character changed since
    /// `before`.
    fn unready_changed(&mut self, before: &[Option<Slot>; SLOTS]) {
        for (slot, was) in self.slots.iter_mut().zip(before).skip(1) {
            if let (Some(slot), Some(was)) = (slot, was)
                && slot.playing != was.playing
            {
                slot.ready = false;
            }
        }
    }

    /// The host puts `npc` in a free companion place, or takes it out again.
    /// Refused for a companion a guest plays, one the story made
    /// unavailable or requires, one the lobby does not list, and a third
    /// companion. Whether it changed.
    pub fn fill(&mut self, npc: u8) -> bool {
        let Some(companion) = self.companion(npc) else {
            return false;
        };
        if companion.choice != Choice::Open || self.played_by(npc).is_some() {
            return false;
        }
        if self.with_party.contains(&npc) {
            self.with_party.retain(|&held| held != npc);
            return true;
        }
        if self.party_with(npc, None) > COMPANION_PLACES {
            return false;
        }
        self.with_party.push(npc);
        true
    }

    /// Sets whether slot `slot` is currently inside character creation.
    pub fn set_creating(&mut self, slot: usize, on: bool) {
        if let Some(Some(place)) = self.slots.get_mut(slot) {
            place.creating = on;
            if on && slot > 0 {
                place.ready = false;
            }
        }
    }

    /// Stores the character the player in `slot` made. A guest (`slot > 0`)
    /// then plays it (`Playing::NewPc`), with the Ready mark cleared.
    /// Refused for a guest while a guest plays the story's character, and
    /// while no place for a new character is free, as `choose` refuses
    /// `Pick::NewPc` then. The player is done making it either way
    /// (`creating`), so a refused character never keeps the host from
    /// starting the game.
    pub fn submit_character(&mut self, slot: usize, character: LobbyCharacter) -> bool {
        let refused = slot > 0 && (self.hero_slot() != 0 || !self.room_for_new(slot));
        let Some(Some(place)) = self.slots.get_mut(slot) else {
            return false;
        };
        place.creating = false;
        if refused {
            return false;
        }
        place.character = Some(character);
        if slot > 0 {
            place.playing = Playing::NewPc;
            place.ready = false;
        }
        true
    }

    /// The players' own characters the next `reset` offers. `party_pcs` is
    /// whether the lobby is one of the players' own characters: the save's
    /// own flag, or true for a new game (`is_new_game`). In such a lobby
    /// every guest makes a character by default, and each guest's own saved
    /// character (`pcs`) goes to its player. Called before `reset`, which
    /// gives every guest their default (`default_playing`).
    pub fn set_multi_pc(&mut self, party_pcs: bool, is_new_game: bool, pcs: Vec<LobbyPc>) {
        self.party_pcs = party_pcs || is_new_game;
        self.is_new_game = is_new_game;
        self.pcs = pcs;
    }

    /// The host retires the saved character in `pc_slot` for good: the
    /// lobby no longer offers it, and the host's game retires it once the
    /// world is made (`SimWorld::retire_pc`), its worn items going to the
    /// party's inventory. Refused while a player claims it. Whether it was
    /// retired.
    pub fn retire(&mut self, pc_slot: u8) -> bool {
        if self.custom_pc_by(pc_slot).is_some() {
            return false;
        }
        let before = self.pcs.len();
        self.pcs.retain(|pc| pc.slot != pc_slot);
        self.pcs.len() < before
    }

    /// Why the host may not start the game now, if anything stops it.
    pub fn not_ready(&self) -> Option<NotReady> {
        let occupied = || (0..SLOTS).filter_map(|slot| Some((slot, self.slots[slot].as_ref()?)));
        if let Some((slot, _)) = occupied().find(|(_, place)| place.creating) {
            return Some(NotReady::Creating(slot));
        }
        let made = self.slots[0]
            .as_ref()
            .is_some_and(|host| host.character.is_some())
            || self.summary.as_ref().is_some_and(|s| !s.hero.is_empty());
        if self.is_new_game && !made {
            return Some(NotReady::NoMainCharacter);
        }
        if self.multi_pc() && self.hero_slot() != 0 {
            return Some(NotReady::HeroNotHost);
        }
        if self.places_taken() > MOST_GUEST_PCS
            && let Some(slot) = (1..SLOTS).rfind(|&slot| self.playing(slot) == Some(Playing::NewPc))
        {
            return Some(NotReady::NoRoom(slot));
        }
        occupied()
            .find(|(slot, place)| {
                *slot > 0 && place.playing == Playing::NewPc && place.character.is_none()
            })
            .map(|(slot, _)| NotReady::NothingToPlay(slot))
    }

    /// Whether the host may start the game now (`not_ready` says why not).
    /// The host's Start asks this again itself.
    pub fn can_start(&self) -> bool {
        self.not_ready().is_none()
    }

    /// Sets the Ready mark of the guest in slot `slot`.
    pub fn ready(&mut self, slot: usize, on: bool) {
        if slot > 0
            && let Some(Some(place)) = self.slots.get_mut(slot)
        {
            place.ready = on;
        }
    }

    /// A new save for the lobby: its summary, its companions and the
    /// companions in its party now (`current`). Every guest choice of the
    /// old save is dropped. The host plays the story's character again. The
    /// host's places start as the save's party, then each guest is given
    /// their default (`default_playing`, after the players' own characters
    /// `set_multi_pc` gave) in slot order. Every Ready mark is cleared.
    pub fn reset(&mut self, summary: Summary, companions: Vec<Companion>, current: &[u8]) {
        self.set_playing(0, Playing::Hero);
        if let Some(host) = &mut self.slots[0] {
            host.creating = false;
            host.character = None;
        }
        self.summary = Some(summary);
        self.companions = companions;
        self.with_party = (current.iter().copied())
            .filter(|&npc| {
                self.companion(npc)
                    .is_some_and(|companion| companion.choice == Choice::Open)
            })
            .collect();
        let guests: Vec<usize> = (1..SLOTS)
            .filter(|&slot| self.slots[slot].is_some())
            .collect();
        for &slot in &guests {
            self.set_playing(slot, Playing::Droid);
        }
        for slot in guests {
            let player =
                (self.slots[slot].as_ref()).map_or(sim::PlayerId::NONE, |place| place.player);
            let playing = self.default_playing(player);
            if let Some(Some(place)) = self.slots.get_mut(slot) {
                place.playing = playing;
                place.ready = false;
                place.creating = false;
                place.character = None;
            }
        }
    }

    /// Each occupied slot when the game starts, by slot: its simulation
    /// seat and what it plays. The slot that plays the story's character
    /// sits in the first seat. The other occupied slots sit in the seats
    /// after it, in slot order.
    pub fn seats(&self) -> Vec<(usize, u8, Playing)> {
        let hero = self.hero_slot();
        let mut next = 0u8;
        (0..SLOTS)
            .filter_map(|slot| {
                let playing = self.playing(slot)?;
                let seat = if slot == hero {
                    0
                } else {
                    next += 1;
                    next
                };
                Some((slot, seat, playing))
            })
            .collect()
    }
}

pub use probes::probes;

/// The lobby's checks (`kjk sim probes --only lobby`), and the sample lobbies
/// the network's and the screen's checks use.
pub mod probes {
    use super::*;
    use Choice::{Open, Required, Unavailable};
    use Playing::{Companion as Plays, CustomPc as Own, Droid, Hero, NewPc as New};

    /// A companion numbered `npc`, named "companion" and its number.
    pub fn companion(npc: u8, choice: Choice) -> Companion {
        Companion {
            npc,
            name: format!("companion {npc}").into_bytes(),
            portrait: String::new(),
            class: b"Soldier".to_vec(),
            level: 1,
            choice,
        }
    }

    /// A KOTOR save named "Test".
    pub fn summary() -> Summary {
        Summary {
            save: b"Test".to_vec(),
            area: b"Area".to_vec(),
            game: Game::K1,
            saved: 0,
            hero: b"Hero".to_vec(),
            hero_class: b"Scout".to_vec(),
            hero_level: 1,
            hero_portrait: String::new(),
        }
    }

    /// A lobby on a save whose companions are `companions` and whose party
    /// is `current`, joined by `guests` guests.
    pub fn lobby(companions: &[(u8, Choice)], current: &[u8], guests: usize) -> Lobby {
        let mut lobby = Lobby::new("host".into(), "ja".into(), Collision::Limited);
        let companions = (companions.iter())
            .map(|&(npc, choice)| companion(npc, choice))
            .collect();
        lobby.reset(summary(), companions, current);
        for guest in 0..guests {
            lobby.join(format!("guest {guest}"), player(guest));
        }
        lobby
    }

    /// The lasting id of the sample lobbies' guest `guest`.
    pub fn player(guest: usize) -> sim::PlayerId {
        sim::PlayerId(100 + guest as u64)
    }

    /// A saved guest's character in `slot`, of the player with id `owner`,
    /// named `owner_name`.
    pub fn saved_pc(slot: u8, owner: sim::PlayerId, owner_name: &str) -> LobbyPc {
        LobbyPc {
            slot,
            name: format!("character {slot}").into_bytes(),
            class: b"Scout".to_vec(),
            level: 2,
            portrait: String::new(),
            owner: owner_name.into(),
            player: owner,
        }
    }

    /// The usual save of a multi-PC session with the guests' characters
    /// `pcs` (slot, owner) and the guests `guests` (name, id) joined in
    /// turn.
    pub fn own_lobby(pcs: &[(u8, sim::PlayerId)], guests: &[(&str, sim::PlayerId)]) -> Lobby {
        let mut lobby = Lobby::new("host".into(), "ja".into(), Collision::Limited);
        let pcs = (pcs.iter())
            .map(|&(slot, owner)| saved_pc(slot, owner, "someone"))
            .collect();
        lobby.set_multi_pc(true, false, pcs);
        let companions = [(0, Open), (1, Open), (2, Open)]
            .map(|(npc, choice)| companion(npc, choice))
            .to_vec();
        lobby.reset(summary(), companions, &[0, 1]);
        for &(name, id) in guests {
            lobby.join(name.into(), id);
        }
        lobby
    }

    /// A character the sample lobbies' guests make.
    pub fn made() -> LobbyCharacter {
        LobbyCharacter {
            class: 0,
            female: false,
            portrait: "po_pmhc01".into(),
            abilities: [14, 14, 12, 12, 10, 10],
            skills: [2, 0, 0, 0, 0, 0, 0, 0],
            name: "Made".into(),
            feats: Vec::new(),
            class_name: b"Soldier".to_vec(),
        }
    }

    /// Bastila (0), Carth (1) and Mission (2) can be chosen, Zaalbar (3) is
    /// taken away, and the party is Bastila and Carth.
    pub fn usual(guests: usize) -> Lobby {
        lobby(
            &[(0, Open), (1, Open), (2, Open), (3, Unavailable)],
            &[0, 1],
            guests,
        )
    }

    /// What a case wants afterwards: whether the operation was made, what
    /// each slot plays, the party, each slot's Ready mark, and each occupied
    /// slot's simulation seat as (slot, seat).
    struct Want {
        made: bool,
        playing: [Option<Playing>; SLOTS],
        party: &'static [u8],
        ready: [bool; SLOTS],
        seats: &'static [(usize, u8)],
    }

    type Case = (&'static str, Lobby, fn(&mut Lobby) -> bool, Want);

    fn mark_ready(lobby: &mut Lobby) {
        lobby.ready(1, true);
        lobby.ready(2, true);
    }

    /// Slot `slot` asks for companion `npc`.
    fn pick(lobby: &mut Lobby, slot: usize, npc: u8, swap: bool) -> bool {
        lobby.choose(slot, Pick::Companion(npc), swap)
    }

    /// Slot `slot` asks to swap for the story's character.
    fn take_hero(lobby: &mut Lobby, slot: usize) -> bool {
        lobby.choose(slot, Pick::Hero, true)
    }

    fn cases() -> Vec<Case> {
        let mut cases: Vec<Case> = vec![
            (
                "joining guests take the save's party",
                usual(2),
                |_| true,
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), Some(Plays(1)), None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a free pick frees the old companion",
                usual(1),
                |lobby| pick(lobby, 1, 2, false),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(2)), None, None],
                    party: &[2, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a swap trades characters and clears both Ready marks",
                usual(2),
                |lobby| {
                    mark_ready(lobby);
                    pick(lobby, 1, 1, true)
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(1)), Some(Plays(0)), None],
                    party: &[1, 0],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "an unavailable companion is refused",
                usual(1),
                |lobby| pick(lobby, 1, 3, false),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "the host cannot give up the main character for a free companion",
                usual(1),
                |lobby| pick(lobby, 0, 2, false),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a third companion is refused",
                usual(0),
                |lobby| lobby.fill(2),
                Want {
                    made: false,
                    playing: [Some(Hero), None, None, None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0)],
                },
            ),
            (
                "a required companion stays when nobody plays it",
                lobby(&[(0, Open), (4, Required)], &[4], 0),
                |_| true,
                Want {
                    made: true,
                    playing: [Some(Hero), None, None, None],
                    party: &[4],
                    ready: [true, false, false, false],
                    seats: &[(0, 0)],
                },
            ),
            (
                "a guest who leaves frees the companion",
                usual(2),
                |lobby| {
                    lobby.leave(2);
                    true
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a new save drops the old choices and gives the main character to the host",
                usual(2),
                |lobby| {
                    pick(lobby, 1, 2, false);
                    take_hero(lobby, 2);
                    mark_ready(lobby);
                    let companions = vec![companion(5, Open), companion(6, Open)];
                    lobby.reset(summary(), companions, &[6]);
                    true
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(6)), Some(Plays(5)), None],
                    party: &[6, 5],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a save with no companions gives droids and refuses choices",
                lobby(&[], &[], 2),
                |lobby| pick(lobby, 1, 0, false),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(Droid), Some(Droid), None],
                    party: &[],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a second request for a companion taken first is refused",
                usual(2),
                |lobby| pick(lobby, 1, 2, false) && !pick(lobby, 2, 2, false),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(2)), Some(Plays(1)), None],
                    party: &[2, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "the host puts a companion in a free place and takes it out",
                usual(0),
                |lobby| lobby.fill(1) && lobby.fill(2) && lobby.fill(2),
                Want {
                    made: true,
                    playing: [Some(Hero), None, None, None],
                    party: &[0],
                    ready: [true, false, false, false],
                    seats: &[(0, 0)],
                },
            ),
            (
                "the host cannot take a guest's companion",
                usual(1),
                |lobby| lobby.fill(0),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a guest takes the main character and the host gets the guest's companion",
                usual(2),
                |lobby| {
                    mark_ready(lobby);
                    take_hero(lobby, 1)
                },
                Want {
                    made: true,
                    playing: [Some(Plays(0)), Some(Hero), Some(Plays(1)), None],
                    party: &[0, 1],
                    ready: [true, false, true, false],
                    seats: &[(0, 1), (1, 0), (2, 2)],
                },
            ),
            (
                "the host takes the main character back",
                usual(2),
                |lobby| take_hero(lobby, 1) && take_hero(lobby, 0),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), Some(Plays(1)), None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a guest with a droid takes the main character and the host gets the droid",
                lobby(&[(0, Open)], &[0], 2),
                |lobby| take_hero(lobby, 2),
                Want {
                    made: true,
                    playing: [Some(Droid), Some(Plays(0)), Some(Hero), None],
                    party: &[0],
                    ready: [true, false, false, false],
                    seats: &[(0, 1), (1, 2), (2, 0)],
                },
            ),
            (
                "a request for the main character that is not a swap is refused",
                usual(1),
                |lobby| lobby.choose(1, Pick::Hero, false),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "the main character's player leaves and the host plays it again",
                usual(2),
                |lobby| {
                    take_hero(lobby, 1);
                    lobby.leave(1);
                    true
                },
                Want {
                    made: true,
                    playing: [Some(Hero), None, Some(Plays(1)), None],
                    party: &[1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (2, 1)],
                },
            ),
            (
                "a guest who plays the main character cannot take a free companion",
                usual(1),
                |lobby| take_hero(lobby, 1) && !pick(lobby, 1, 2, false),
                Want {
                    made: true,
                    playing: [Some(Plays(0)), Some(Hero), None, None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 1), (1, 0)],
                },
            ),
            (
                "a host who plays a companion takes a free one",
                usual(1),
                |lobby| take_hero(lobby, 1) && pick(lobby, 0, 2, false),
                Want {
                    made: true,
                    playing: [Some(Plays(2)), Some(Hero), None, None],
                    party: &[2, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 1), (1, 0)],
                },
            ),
            (
                "the main character's player swaps it for another guest's companion",
                usual(2),
                |lobby| take_hero(lobby, 1) && pick(lobby, 1, 1, true),
                Want {
                    made: true,
                    playing: [Some(Plays(0)), Some(Plays(1)), Some(Hero), None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 1), (1, 2), (2, 0)],
                },
            ),
            (
                "two guests ask for the main character in one step and the second swaps with the first",
                usual(2),
                |lobby| take_hero(lobby, 1) && take_hero(lobby, 2),
                Want {
                    made: true,
                    playing: [Some(Plays(0)), Some(Plays(1)), Some(Hero), None],
                    party: &[0, 1],
                    ready: [true, false, false, false],
                    seats: &[(0, 1), (1, 2), (2, 0)],
                },
            ),
            (
                "a lobby left with no main character gives it to the host",
                usual(2),
                |lobby| {
                    take_hero(lobby, 1);
                    lobby.slots[1] = None;
                    lobby.keep_one_hero()
                },
                Want {
                    made: true,
                    playing: [Some(Hero), None, Some(Plays(1)), None],
                    party: &[1],
                    ready: [true, false, false, false],
                    seats: &[(0, 0), (2, 1)],
                },
            ),
        ];
        cases.extend(own_cases());
        cases
    }

    /// The cases of a lobby of the players' own characters. Players `A`,
    /// `B` and `X` have characters in the save's slots 1, 2 and 3 when a
    /// case lists them; `C` and `D` have none.
    fn own_cases() -> Vec<Case> {
        const A: sim::PlayerId = sim::PlayerId(7);
        const B: sim::PlayerId = sim::PlayerId(8);
        const C: sim::PlayerId = sim::PlayerId(9);
        const D: sim::PlayerId = sim::PlayerId(10);
        const X: sim::PlayerId = sim::PlayerId(11);
        let three = [true, false, false, false];
        vec![
            (
                "two players with the same name each get their own character",
                own_lobby(&[(1, A), (2, B)], &[("Mia", B), ("Mia", A)]),
                |_| true,
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Own(2)), Some(Own(1)), None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "players who come back in each other's slots get their own characters",
                own_lobby(&[(1, A), (2, B)], &[("Mia", A), ("Kim", B)]),
                |lobby| {
                    lobby.leave(1);
                    lobby.leave(2);
                    lobby.join_at(2, "Mia".into(), A) && lobby.join_at(1, "Kim".into(), B)
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Own(2)), Some(Own(1)), None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a guest cannot take the main character in a lobby of own characters",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| take_hero(lobby, 1),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(New), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "the host cannot hand the main character over in a lobby of own characters",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| pick(lobby, 1, 0, false) && !pick(lobby, 0, 0, true),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a guest cannot take the character of a player in the lobby",
                own_lobby(&[(1, A)], &[("Kim", C), ("Mia", A)]),
                |lobby| lobby.choose(1, Pick::CustomPc(1), true),
                Want {
                    made: false,
                    playing: [Some(Hero), Some(New), Some(Own(1)), None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a guest borrows the character of a player who is not here",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| lobby.choose(1, Pick::CustomPc(1), false),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Own(1)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a borrowed character goes back to its player when they join",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| {
                    let borrowed = lobby.choose(1, Pick::CustomPc(1), false);
                    lobby.ready(1, true);
                    borrowed
                        && lobby.join("Mia".into(), A) == Some(2)
                        && lobby.submit_character(1, made())
                        && lobby.can_start()
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(New), Some(Own(1)), None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
            (
                "a refused character does not keep the game from starting",
                own_lobby(&[(1, A)], &[("Mia", A)]),
                |lobby| {
                    lobby.set_creating(1, true);
                    !lobby.can_start() && !lobby.submit_character(1, made()) && lobby.can_start()
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Own(1)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "the game cannot start until a guest has made a character",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| {
                    let refused = lobby.not_ready() == Some(NotReady::NothingToPlay(1));
                    refused && lobby.submit_character(1, made()) && lobby.can_start()
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(New), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a guest who chooses a companion lets the game start",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| pick(lobby, 1, 0, false) && lobby.can_start(),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "the host retires a saved character that nobody claims",
                own_lobby(&[(1, A), (2, B)], &[("Mia", A)]),
                |lobby| !lobby.retire(1) && lobby.retire(2) && lobby.pcs.len() == 1,
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Own(1)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "retiring the save's only character keeps the lobby one of own characters",
                own_lobby(&[(1, A)], &[("Kim", C)]),
                |lobby| pick(lobby, 1, 0, false) && lobby.retire(1) && lobby.multi_pc(),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "no new character for a guest who has a saved one",
                own_lobby(&[(1, A)], &[("Mia", A)]),
                |lobby| !lobby.choose(1, Pick::NewPc, false) && !lobby.submit_character(1, made()),
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Own(1)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "no new character while the saved ones fill every place",
                own_lobby(&[(1, A), (2, B), (3, X)], &[("Kim", C)]),
                |lobby| {
                    !lobby.room_for_new(1)
                        && !lobby.choose(1, Pick::NewPc, false)
                        && !lobby.submit_character(1, made())
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(Plays(0)), None, None],
                    party: &[0, 1],
                    ready: three,
                    seats: &[(0, 0), (1, 1)],
                },
            ),
            (
                "a new character takes the last place, and a retirement makes another",
                own_lobby(&[(1, A), (2, B)], &[("Kim", C), ("Lee", D)]),
                |lobby| {
                    !lobby.choose(2, Pick::NewPc, false)
                        && lobby.retire(1)
                        && lobby.choose(2, Pick::NewPc, false)
                },
                Want {
                    made: true,
                    playing: [Some(Hero), Some(New), Some(New), None],
                    party: &[1],
                    ready: three,
                    seats: &[(0, 0), (1, 1), (2, 2)],
                },
            ),
        ]
    }

    /// The heroes among the occupied slots of `lobby`.
    fn heroes(lobby: &Lobby) -> usize {
        (0..SLOTS)
            .filter(|&slot| lobby.playing(slot) == Some(Hero))
            .count()
    }

    /// The operations a long run of lobby changes picks from, by number.
    const OPERATIONS: u64 = 7;

    /// Applies operation `which` (a number below `OPERATIONS`) with the numbers
    /// `slot` and `npc` to `lobby`.
    fn operate(lobby: &mut Lobby, which: u64, slot: usize, npc: u8) {
        match which {
            0 => {
                lobby.choose(slot, Pick::Hero, true);
            }
            1 => {
                pick(lobby, slot, npc, slot.is_multiple_of(2));
            }
            2 => {
                lobby.fill(npc);
            }
            3 => lobby.leave(slot),
            4 => {
                lobby.join(format!("guest {npc}"), player(usize::from(npc)));
            }
            5 => {
                let companions = vec![companion(npc, Open), companion(npc + 1, Required)];
                lobby.reset(summary(), companions, &[npc]);
            }
            _ => lobby.ready(slot, npc.is_multiple_of(2)),
        }
    }

    /// Ten thousand changes picked by a fixed sequence of numbers: after each
    /// one, exactly one occupied slot plays the story's character.
    fn always_one_hero() -> Result<String, String> {
        let mut lobby = usual(2);
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for step in 0..10_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let which = state % OPERATIONS;
            let slot = (state >> 8) as usize % SLOTS;
            let npc = (state >> 16) as u8 % 5;
            operate(&mut lobby, which, slot, npc);
            if heroes(&lobby) != 1 {
                return Err(format!(
                    "step {step}, operation {which} on slot {slot} and companion {npc}: slots {:?}",
                    lobby.slots
                ));
            }
        }
        Ok("10000 changes, one main character after each".into())
    }

    /// Each case's operation on its lobby, compared with what it wants;
    /// then a long run of changes that must always leave one main
    /// character.
    pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
        let mut checks: Vec<_> = cases()
            .into_iter()
            .map(|(name, mut lobby, operation, want)| {
                let made = operation(&mut lobby);
                let playing: Vec<Option<Playing>> =
                    (0..SLOTS).map(|slot| lobby.playing(slot)).collect();
                let ready: Vec<bool> = (lobby.slots.iter())
                    .map(|slot| slot.as_ref().is_some_and(|slot| slot.ready))
                    .collect();
                let party = lobby.party();
                let seats: Vec<(usize, u8)> = (lobby.seats().into_iter())
                    .map(|(slot, seat, _)| (slot, seat))
                    .collect();
                let seen = format!(
                    "made {made}, playing {playing:?}, party {party:?}, ready {ready:?}, seats {seats:?}"
                );
                let ok = made == want.made
                    && playing == want.playing
                    && party == want.party
                    && ready == want.ready
                    && seats == want.seats;
                (name, if ok { Ok(seen) } else { Err(seen) })
            })
            .collect();
        checks.push((
            "no run of changes leaves the lobby without exactly one main character",
            always_one_hero(),
        ));
        checks
    }
}
