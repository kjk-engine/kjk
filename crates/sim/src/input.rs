//! What reaches the sim from outside: one command per seat per tick.
//!
//! A seat is a party slot. The local player, a remote player, an AI
//! companion and a replay all arrive the same way, as a seat's command; the
//! sim never knows which of them sent it. The commands are kept ordered by
//! seat, so the order they arrived in (network, threads) cannot change a
//! step: that is the canonical input order.

use std::collections::BTreeMap;

use crate::action::Action;
use crate::wire::{DecodeError, Reader, Writer};

/// A party slot, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seat(pub u8);

/// One seat's command for one tick, shaped like JA's user command
/// (`usercmd_t`): where the player looks, signed axes from -127 to 127
/// (up jumps, down crouches) and button bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Command {
    /// Pitch, yaw and roll as JA sends them: 65 536 to the turn, pitch
    /// positive looking down, yaw positive turning left (from +X).
    pub angles: [i16; 3],
    pub forward: i8,
    pub right: i8,
    pub up: i8,
    pub buttons: u16,
    /// Which weapon to hold (JA's `weapon`): 0 the right hand's, 1 the left
    /// hand's (or a second saber).
    pub weapon: u8,
    /// Which power the force button uses (JA's `forcesel`): a `spells.2da`
    /// row the character knows, or 0 for none.
    pub force: u16,
    /// The player's answer to its conversation (`script::dialogue::answer`):
    /// held until the next one; the authority answers when its count moves.
    pub reply: u8,
    /// Where the line through the middle of the player's screen runs, off
    /// the third-person one (`combat::mind::crosshair`), across the view,
    /// in `mind::AIM_STEP`s along x, y and z: none for JA's third-person
    /// camera, the eyes' drawn place for the player's own eyes
    /// (`mind::aim_for`). Its shots go where that line meets.
    pub aim: [i8; 3],
    /// Bits held beyond `buttons` (`holds`): the duel modes' block and
    /// kick (`saber::duel`), and a blaster's aim and feat attack.
    pub holds: u16,
    /// Extra held input bits (Phase 2B.2): bits 0..16 are reserved for
    /// first-party inputs (Phase 2C vehicles), and bits 16..64 (48 bits) are
    /// assigned to mods' `held` inputs at profile mount.
    pub extra: u64,
}

impl Command {
    /// This command's view, view-state flags (`KEEP_OUT`, `LOWERED`, `EYES`)
    /// and selections (weapon, power, answer) with nothing moved or pressed:
    /// a seat that is there but sends nothing.
    pub fn idle(&self) -> Command {
        Command {
            angles: self.angles,
            weapon: self.weapon,
            force: self.force,
            reply: self.reply,
            aim: self.aim,
            holds: self.holds & (holds::KEEP_OUT | holds::LOWERED | holds::EYES),
            ..Command::default()
        }
    }

    /// Presses the weapon's other mode, whatever is in hand: the alternate
    /// attack and a blaster's feat attack.
    pub fn other_mode(&mut self) {
        self.buttons |= buttons::ALT_ATTACK;
        self.holds |= holds::FEAT;
    }

    /// Whether this command holds an attack: [Attack], [Alt attack], a
    /// blaster's [Feat attack], or a bare-handed [Grab].
    pub fn attacks(&self) -> bool {
        self.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
            || self.holds & (holds::FEAT | holds::GRAB) != 0
    }

    /// Lets go of every attack: [Attack] and [Alt attack], a blaster's
    /// [Feat attack], a bare-handed [Grab], and [Aim], which raises the gun.
    pub fn drop_attacks(&mut self) {
        self.buttons &= !(buttons::ATTACK | buttons::ALT_ATTACK);
        self.holds &= !(holds::FEAT | holds::AIM | holds::GRAB);
    }

    /// Turns this command into a walk. It holds the walking button, and its
    /// axes are cut to the walk axis JA's client sends with it
    /// (`minds.tasks.walk_axis`). JA's movement lets the button go with
    /// fuller axes.
    pub fn walk(&mut self) {
        self.walk_with_rules(&rules::DEFAULTS);
    }

    /// [`Self::walk`] reading a live [`rules::RuleBook`].
    pub fn walk_with_rules(&mut self, book: &rules::RuleBook) {
        let most = book.minds.tasks.walk_axis;
        self.buttons |= buttons::WALKING;
        self.forward = self.forward.clamp(-most, most);
        self.right = self.right.clamp(-most, most);
    }
}

/// Button bits of `Command::buttons`, JA's where JA has them.
pub mod buttons {
    /// Fire, or swing (`BUTTON_ATTACK`).
    pub const ATTACK: u16 = 1;
    /// The weapon's other mode (`BUTTON_ALT_ATTACK`).
    pub const ALT_ATTACK: u16 = 1 << 7;
    /// Walk instead of run (`BUTTON_WALKING`; JA's client sends it with
    /// axes of 64).
    pub const WALKING: u16 = 1 << 4;
    /// Use what the player looks at (`BUTTON_USE`): open a door, go
    /// through one that leads out.
    pub const USE: u16 = 1 << 5;
    /// Use held without using what it faces: what revives a downed party
    /// member ahead (`world::falls`; `USE` alone does not). A revive
    /// chosen in the target block holds it (`target::Reviving`), as does
    /// `--moves`' `use` (`moves::USE`). The use key's press is the
    /// target's chosen action (`Action::Use`,
    /// `docs/UI.md`).
    pub const USE_HELD: u16 = 1 << 8;
    /// Grip (`BUTTON_FORCEGRIP`).
    pub const FORCE_GRIP: u16 = 1 << 6;
    /// The selected power (`BUTTON_FORCEPOWER`).
    pub const FORCE_POWER: u16 = 1 << 9;
    /// Lightning (`BUTTON_FORCE_LIGHTNING`).
    pub const FORCE_LIGHTNING: u16 = 1 << 10;
    /// Drain (`BUTTON_FORCE_DRAIN`).
    pub const FORCE_DRAIN: u16 = 1 << 11;
    /// The next saber style, on a press: JA's `saberAttackCycle` console
    /// command, carried with the command so it replays and predicts.
    pub const SABER_STYLE: u16 = 1 << 12;
    /// Charge a grenade while held, throw it on release (JA throws its
    /// thermal detonator as a weapon; here grenades are KOTOR's items, on a
    /// button of their own).
    pub const GRENADE: u16 = 1 << 13;
    /// Use a healing item: an antidote while poisoned or weakened, else
    /// the first medpac (a droid: repair kit) or squad stim carried (JA's
    /// bacta is a holdable item; KOTOR's are consumables, `combat::items`).
    pub const MEDPAC: u16 = 1 << 14;
    /// Put up the first energy shield carried.
    pub const SHIELD: u16 = 1 << 15;
    /// Take the first stim carried.
    pub const STIM: u16 = 1 << 3;
    /// Turn stealth mode on or off, on a press (`world::covert`, spec S11).
    pub const STEALTH: u16 = 1 << 1;
    /// Lay the best trap kit the party carries that the character can set
    /// at the character's feet, on a press (`traps::best_kit`, spec S9).
    pub const LAY_MINE: u16 = 1 << 2;
}

/// A command's held flags (`Command::holds`) as these bytes hold them.
/// They take two bytes since the flags grew past eight
/// (`bumps/held-flags-wide.toml`). Before that they took one byte, and
/// `stored` says whether that byte is there at all.
pub(crate) fn held_flags(input: &mut Reader, stored: bool) -> Result<u16, DecodeError> {
    if input.since(crate::since::snapshot::HELD_FLAGS_WIDE) {
        return input.u16();
    }
    if !stored {
        return Ok(0);
    }
    Ok(u16::from(input.u8()?))
}

/// Bits of `Command::holds`: the buttons beyond JA's. The duel modes add
/// block and kick (`saber::duel`). Blasters add aim and the feat attack.
pub mod holds {
    /// Hold the blade up to block (the duel modes' block button); held
    /// with attack, the block faces the way the player moves. Held while
    /// running, it blocks at the normal run speed.
    pub const BLOCK: u16 = 1;
    /// Kick with any weapon in hand, on a press (the duel modes).
    pub const KICK: u16 = 1 << 1;
    /// Hold a blaster up to aim.
    pub const AIM: u16 = 1 << 2;
    /// A blaster's feat attack.
    pub const FEAT: u16 = 1 << 3;
    /// Fire a wrist launcher's dart or rocket.
    pub const LAUNCHER: u16 = 1 << 4;
    /// Grab the enemy in front with bare hands.
    pub const GRAB: u16 = 1 << 5;
    /// Keep the weapon in hand out. The view holds this for its player's
    /// own character, in first and in third person. A weapon that is out
    /// then stays out after a fight, as if its player had drawn it
    /// (`combat::Sheath::Drawn`), until the holster key puts it away.
    pub const KEEP_OUT: u16 = 1 << 8;
    /// Hold the weapon in hand low (the low ready). The view holds this for
    /// its player's own character from a tap of the draw or holster key
    /// until the player aims, attacks, blocks or taps the key again
    /// (`game::holster_view`). A gun is held low before the body (the view's
    /// pose). A blade stays in hand unlit: a lightsaber turns off, and any
    /// other blade is held as it is before a fight. A press of an attack
    /// lights the blade at once, as in Stealth Mode (`motion::weapon`).
    pub const LOWERED: u16 = 1 << 9;
    /// The player looks through the character's own eyes, in first person.
    /// The view holds this in every command of its player's own character
    /// while it does (`game::play_view`). A gun raised to the eye then fires
    /// from the line through the middle of the screen, under which the view
    /// holds the gun, rather than from beside the eyes
    /// (`world::firing::shot_muzzle`).
    pub const EYES: u16 = 1 << 10;
}

/// How many seats there can be: every value of a `Seat`.
pub const SEATS: usize = 256;

/// The commands of one tick, in canonical order, and how far behind each
/// seat's player saw the world when it made its command (its view lag,
/// I22 C18: the authority tests its hits against the world as it was
/// then; none for a seat on the host or unknown).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickInput {
    commands: BTreeMap<Seat, Command>,
    views: BTreeMap<Seat, u16>,
    /// Seats' actions, by seat, each seat's in the order it sent them.
    actions: Vec<(Seat, Action)>,
}

impl TickInput {
    /// Sets a seat's command, returning the one it replaces. A transport
    /// delivers at most one per seat per tick; a replaced command is the
    /// caller's bug to report.
    pub fn insert(&mut self, seat: Seat, command: Command) -> Option<Command> {
        self.commands.insert(seat, command)
    }

    /// Commands by seat, lowest first.
    pub fn iter(&self) -> impl Iterator<Item = (Seat, &Command)> {
        self.commands.iter().map(|(seat, command)| (*seat, command))
    }

    pub fn get(&self, seat: Seat) -> Option<&Command> {
        self.commands.get(&seat)
    }

    /// Takes a seat's command away, returning it.
    pub fn remove(&mut self, seat: Seat) -> Option<Command> {
        self.commands.remove(&seat)
    }

    /// Sets how many milliseconds behind the authority `seat`'s player saw
    /// the world (the time its presented view showed, against the tick its
    /// command is for); 0 clears it.
    pub fn set_view_lag(&mut self, seat: Seat, ms: u16) {
        if ms == 0 {
            self.views.remove(&seat);
        } else {
            self.views.insert(seat, ms);
        }
    }

    /// `seat`'s view lag (ms), 0 when none was given.
    pub fn view_lag(&self, seat: Seat) -> u16 {
        self.views.get(&seat).copied().unwrap_or(0)
    }

    /// Adds `seat`'s action after any it already has this tick.
    pub fn act(&mut self, seat: Seat, action: Action) {
        let at = self.actions.partition_point(|(other, _)| *other <= seat);
        self.actions.insert(at, (seat, action));
    }

    /// The actions in canonical order: by seat, then as each seat sent
    /// them.
    pub fn actions(&self) -> &[(Seat, Action)] {
        &self.actions
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// The count takes two bytes: every seat a `Seat` can name (256) has
    /// room, so encoding cannot fail.
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.commands.len() as u16);
        for (seat, command) in &self.commands {
            out.u8(seat.0);
            // Every field by name: a new one does not compile until it is
            // written here and read in `decode`.
            let Command {
                angles,
                forward,
                right,
                up,
                buttons,
                weapon,
                force,
                reply,
                aim,
                holds,
                extra,
            } = *command;
            for angle in angles {
                out.u16(angle as u16);
            }
            out.i8(forward);
            out.i8(right);
            out.i8(up);
            out.u16(buttons);
            out.u8(weapon);
            out.u16(force);
            out.u8(reply);
            for step in aim {
                out.i8(step);
            }
            out.u16(holds);
            out.varint(extra);
        }
        out.u16(self.views.len() as u16);
        for (seat, lag) in &self.views {
            out.u8(seat.0);
            out.u16(*lag);
        }
        out.u32(u32::try_from(self.actions.len()).expect("fewer than 2^32 actions"));
        for (seat, action) in &self.actions {
            out.u8(seat.0);
            action.encode(out);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Self::decode_with_retired(input, false)
    }

    pub(crate) fn decode_with_retired(
        input: &mut Reader,
        drop_retired: bool,
    ) -> Result<Self, DecodeError> {
        let at = input.at();
        let count = input.u16()?;
        if usize::from(count) > SEATS {
            return Err(input.invalid("seat count", at));
        }
        let mut commands = BTreeMap::new();
        let mut last: Option<u8> = None;
        for _ in 0..count {
            let at = input.at();
            let seat = input.u8()?;
            // Encoded in seat order, each seat once: anything else was not
            // written by `encode`.
            if last.is_some_and(|last| seat <= last) {
                return Err(input.invalid("seat order", at));
            }
            last = Some(seat);
            let mut angles = [0i16; 3];
            for angle in &mut angles {
                *angle = input.u16()? as i16;
            }
            let command = Command {
                angles,
                forward: input.i8()?,
                right: input.i8()?,
                up: input.i8()?,
                buttons: input.u16()?,
                weapon: input.u8()?,
                force: input.u16()?,
                reply: input.u8()?,
                aim: [input.i8()?, input.i8()?, input.i8()?],
                holds: held_flags(input, true)?,
                extra: if input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B) {
                    input.varint()?
                } else {
                    0
                },
            };
            commands.insert(Seat(seat), command);
        }
        let at = input.at();
        let count = input.u16()?;
        if usize::from(count) > SEATS {
            return Err(input.invalid("view count", at));
        }
        let mut views = BTreeMap::new();
        let mut last: Option<u8> = None;
        for _ in 0..count {
            let at = input.at();
            let seat = input.u8()?;
            let lag = input.u16()?;
            if last.is_some_and(|last| seat <= last) || lag == 0 {
                return Err(input.invalid("view", at));
            }
            last = Some(seat);
            views.insert(Seat(seat), lag);
        }
        let mut actions: Vec<(Seat, Action)> = Vec::new();
        let mut last_action_seat: Option<Seat> = None;
        for _ in 0..input.u32()? {
            let at = input.at();
            let seat = Seat(input.u8()?);
            if last_action_seat.is_some_and(|last| last > seat) {
                return Err(input.invalid("action order", at));
            }
            last_action_seat = Some(seat);
            if let Some(action) = Action::decode_in_replay(input, drop_retired)? {
                actions.push((seat, action));
            }
        }
        Ok(TickInput {
            commands,
            views,
            actions,
        })
    }
}
