//! The co-op lobby's state on the wire (the `Lobby` message). The host sends
//! the whole state on every change, so a guest never merges anything.
//!
//! ```text
//! lobby     = flags u8 (1: a save is chosen, 2: a new game, 4: a lobby
//!             of the players' own characters), [summary],
//!             saber rules text, collision u8, show replies u8 (0 off, 1 on),
//!             cheats u8, count u8, companion*, count u8, npc u8*,
//!             count u8, pc*, slot*   (exactly SLOTS of them)
//! summary   = save bytes, area bytes, game u8 (0 KOTOR, 1 KOTOR 2),
//!             saved varint, hero bytes, class bytes, level u8,
//!             portrait text
//! companion = npc u8, name bytes, portrait text, class bytes, level u8,
//!             choice u8 (0 open, 1 not available, 2 required)
//! pc        = slot u8, name bytes, class bytes, level u8, portrait text,
//!             owner text, player u64 (its player's lasting id, a hash
//!             that no game can join as: `sim::PlayerId`)
//! slot      = 0 (empty), or 1, name text, player u64 (the player's
//!             lasting id, as for a pc), playing u8 (0 the main character, 1 a
//!             companion then its npc u8, 2 a droid, 3 a saved character
//!             then its slot u8, 4 a new character), ready u8, delay u16,
//!             creating u8, character flag u8 and the character
//! bytes     = varint(len) then the bytes: game text in its code page
//! ```

use ::session::lobby::{
    Collision, Companion, Game, Lobby, LobbyCharacter, LobbyPc, Playing, SLOTS, Slot, Summary,
};
use sim::script::party_choice::Choice;

use crate::wire::{
    MAX_CLIENT_MODS, MAX_TEXT, Reader, WireError, put_text, put_u16, put_u64, put_varint,
};

/// The most companions a lobby lists (KOTOR 2 has 12).
const MAX_COMPANIONS: usize = 16;

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    let bytes = &bytes[..bytes.len().min(MAX_TEXT)];
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn bytes(input: &mut Reader<'_>, what: &'static str) -> Result<Vec<u8>, WireError> {
    let len = input.count(what, MAX_TEXT)?;
    Ok(input.take(len, what)?.to_vec())
}

fn invalid(what: &'static str) -> WireError {
    WireError::Invalid { what }
}

const CHOICES: [Choice; 3] = [Choice::Open, Choice::Unavailable, Choice::Required];
const GAMES: [Game; 2] = [Game::K1, Game::Tsl];

fn code<T: PartialEq>(all: &[T], value: &T) -> u8 {
    all.iter().position(|one| one == value).unwrap_or(0) as u8
}

fn of_code<T: Copy>(all: &[T], code: u8, what: &'static str) -> Result<T, WireError> {
    all.get(usize::from(code)).copied().ok_or(invalid(what))
}

/// Appends `character` (for `SubmitCharacter` and `Lobby`).
pub fn put_lobby_character(out: &mut Vec<u8>, character: &LobbyCharacter) {
    out.push(character.class);
    out.push(u8::from(character.female));
    put_text(out, &character.portrait);
    out.extend_from_slice(&character.abilities);
    out.extend_from_slice(&character.skills);
    put_text(out, &character.name);
    let feats = &character.feats[..character.feats.len().min(64)];
    out.push(feats.len() as u8);
    for &feat in feats {
        put_u16(out, feat);
    }
    put_bytes(out, &character.class_name);
}

/// Reads a `LobbyCharacter` written by `put_lobby_character`.
pub fn read_lobby_character(input: &mut Reader<'_>) -> Result<LobbyCharacter, WireError> {
    let class = input.u8("class")?;
    let female = flag(input, "female")?;
    let portrait = input.text("portrait")?;
    let abilities: [u8; 6] = input
        .take(6, "abilities")?
        .try_into()
        .map_err(|_| invalid("abilities"))?;
    let skills: [u8; 8] = input
        .take(8, "skills")?
        .try_into()
        .map_err(|_| invalid("skills"))?;
    let name = input.text("character name")?;
    let count = input.count("feats", 64)?;
    let feats = (0..count)
        .map(|_| input.u16("feat"))
        .collect::<Result<Vec<_>, WireError>>()?;
    let class_name = bytes(input, "class name")?;
    Ok(LobbyCharacter {
        class,
        female,
        portrait,
        abilities,
        skills,
        name,
        feats,
        class_name,
    })
}

/// Appends `lobby`.
pub fn put_lobby(out: &mut Vec<u8>, lobby: &Lobby) {
    out.push(
        u8::from(lobby.summary.is_some())
            | (u8::from(lobby.is_new_game) << 1)
            | (u8::from(lobby.party_pcs) << 2),
    );
    if let Some(summary) = &lobby.summary {
        put_bytes(out, &summary.save);
        put_bytes(out, &summary.area);
        out.push(code(&GAMES, &summary.game));
        put_varint(out, summary.saved);
        put_bytes(out, &summary.hero);
        put_bytes(out, &summary.hero_class);
        out.push(summary.hero_level);
        put_text(out, &summary.hero_portrait);
    }
    put_text(out, &lobby.saber_rules);
    out.push(lobby.collision.code());
    out.push(u8::from(lobby.show_replies));
    out.push(lobby.cheats.code());
    out.push(u8::from(lobby.allow_client_mods));
    out.push(u8::from(lobby.ja_assets));
    let companions = &lobby.companions[..lobby.companions.len().min(MAX_COMPANIONS)];
    out.push(companions.len() as u8);
    for companion in companions {
        out.push(companion.npc);
        put_bytes(out, &companion.name);
        put_text(out, &companion.portrait);
        put_bytes(out, &companion.class);
        out.push(companion.level);
        out.push(code(&CHOICES, &companion.choice));
    }
    let with_party = &lobby.with_party[..lobby.with_party.len().min(MAX_COMPANIONS)];
    out.push(with_party.len() as u8);
    out.extend_from_slice(with_party);
    let pcs = &lobby.pcs[..lobby.pcs.len().min(SLOTS)];
    out.push(pcs.len() as u8);
    for pc in pcs {
        out.push(pc.slot);
        put_bytes(out, &pc.name);
        put_bytes(out, &pc.class);
        out.push(pc.level);
        put_text(out, &pc.portrait);
        put_text(out, &pc.owner);
        put_u64(out, pc.player.0);
    }
    for slot in &lobby.slots {
        let Some(slot) = slot else {
            out.push(0);
            continue;
        };
        out.push(1);
        put_text(out, &slot.name);
        put_u64(out, slot.player.0);
        match slot.playing {
            Playing::Hero => out.push(0),
            Playing::Companion(npc) => out.extend_from_slice(&[1, npc]),
            Playing::Droid => out.push(2),
            Playing::CustomPc(pc_slot) => out.extend_from_slice(&[3, pc_slot]),
            Playing::NewPc => out.push(4),
        }
        out.push(u8::from(slot.ready));
        put_u16(out, slot.delay_ms);
        let mods = &slot.client_mods[..slot.client_mods.len().min(MAX_CLIENT_MODS)];
        out.push(mods.len() as u8);
        for id in mods {
            put_text(out, id);
        }
        out.push(u8::from(slot.has_ja));
        out.push(u8::from(slot.creating));
        match &slot.character {
            Some(character) => {
                out.push(1);
                put_lobby_character(out, character);
            }
            None => out.push(0),
        }
    }
}

fn flag(input: &mut Reader<'_>, what: &'static str) -> Result<bool, WireError> {
    match input.u8(what)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid(what)),
    }
}

/// Reads a lobby written by `put_lobby`.
pub fn read_lobby(input: &mut Reader<'_>) -> Result<Lobby, WireError> {
    let flags = input.u8("lobby flags")?;
    if flags & !0b111 != 0 {
        return Err(invalid("lobby flags"));
    }
    let has_summary = flags & 1 != 0;
    let is_new_game = flags & 2 != 0;
    let party_pcs = flags & 4 != 0;
    let summary = if has_summary {
        Some(Summary {
            save: bytes(input, "save name")?,
            area: bytes(input, "area name")?,
            game: of_code(&GAMES, input.u8("game")?, "game")?,
            saved: input.varint("saved")?,
            hero: bytes(input, "hero name")?,
            hero_class: bytes(input, "hero class")?,
            hero_level: input.u8("hero level")?,
            hero_portrait: input.text("hero portrait")?,
        })
    } else {
        None
    };
    let saber_rules = input.text("saber rules")?;
    let collision = Collision::from_code(input.u8("collision")?).ok_or(invalid("collision"))?;
    let show_replies = flag(input, "show replies")?;
    let cheats = sim::cheats::Rule::from_code(input.u8("cheats")?).ok_or(invalid("cheats"))?;
    let allow_client_mods = flag(input, "allow client mods")?;
    let ja_assets = flag(input, "ja assets")?;
    let count = input.count("companions", MAX_COMPANIONS)?;
    let companions = (0..count)
        .map(|_| {
            Ok(Companion {
                npc: input.u8("npc")?,
                name: bytes(input, "companion name")?,
                portrait: input.text("portrait")?,
                class: bytes(input, "companion class")?,
                level: input.u8("level")?,
                choice: of_code(&CHOICES, input.u8("choice")?, "choice")?,
            })
        })
        .collect::<Result<Vec<_>, WireError>>()?;
    let count = input.count("with party", MAX_COMPANIONS)?;
    let with_party = input.take(count, "with party")?.to_vec();
    let pc_count = input.count("pcs", SLOTS)?;
    let pcs = (0..pc_count)
        .map(|_| {
            Ok(LobbyPc {
                slot: input.u8("pc slot")?,
                name: bytes(input, "pc name")?,
                class: bytes(input, "pc class")?,
                level: input.u8("pc level")?,
                portrait: input.text("pc portrait")?,
                owner: input.text("pc owner")?,
                player: sim::PlayerId(input.u64("pc player")?),
            })
        })
        .collect::<Result<Vec<_>, WireError>>()?;
    let mut slots: [Option<Slot>; SLOTS] = Default::default();
    for slot in &mut slots {
        if !flag(input, "slot")? {
            continue;
        }
        let name = input.text("player name")?;
        let player = sim::PlayerId(input.u64("player id")?);
        let playing = match input.u8("playing")? {
            0 => Playing::Hero,
            1 => Playing::Companion(input.u8("npc")?),
            2 => Playing::Droid,
            3 => Playing::CustomPc(input.u8("pc slot")?),
            4 => Playing::NewPc,
            _ => return Err(invalid("playing")),
        };
        let ready = flag(input, "ready")?;
        let delay_ms = input.u16("delay")?;
        let mod_count = input.count("slot client mods", MAX_CLIENT_MODS)?;
        let mut client_mods = Vec::with_capacity(mod_count);
        for _ in 0..mod_count {
            client_mods.push(input.text("slot client mod")?);
        }
        let has_ja = flag(input, "slot has ja")?;
        let creating = flag(input, "creating")?;
        let character = if flag(input, "character")? {
            Some(read_lobby_character(input)?)
        } else {
            None
        };
        *slot = Some(Slot {
            name,
            player,
            playing,
            ready,
            delay_ms,
            client_mods,
            has_ja,
            creating,
            character,
        });
    }
    Ok(Lobby {
        summary,
        saber_rules,
        collision,
        show_replies,
        cheats,
        allow_client_mods,
        ja_assets,
        companions,
        with_party,
        pcs,
        is_new_game,
        party_pcs,
        slots,
    })
}
