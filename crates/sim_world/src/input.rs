//! Per-seat commands and button/hold bit flags shared across `sim` and combat crates.

/// A party slot, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seat(pub u8);

/// How many seats there can be: every value of a `Seat`.
pub const SEATS: usize = 256;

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
    /// Extra held input bits (Phase 2B.2): bits 0..16 are the vehicle buttons
    /// of a character in a seat (`craft::vehicle_buttons`), and bits 16..64
    /// (48 bits) are assigned to mods' `held` inputs at profile mount.
    pub extra: u64,
    /// How fast a character in a pilot's seat turns the vehicle
    /// ([`VehicleAxes`]). It is 0 for everybody on foot.
    pub vehicle_axes: VehicleAxes,
}

// The world keeps a command for every seat of every tick that it can go back to. The rates of a
// vehicle fill what was padding before, so they cost no memory.
const _: () = assert!(size_of::<Command>() == 32);

/// The turn rates that a pilot asks for, packed into 32 bits. Pitch and yaw have
/// 11 bits each and roll has 10. The nose goes up, to the left and over the right
/// wing when they are positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VehicleAxes(pub u32);

impl VehicleAxes {
    /// The largest value of pitch, yaw and roll.
    const MOST: [i32; 3] = [1_023, 1_023, 511];
    /// The first bit of each.
    const SHIFT: [u32; 3] = [0, 11, 22];
    const BITS: [u32; 3] = [11, 11, 10];
    /// A full rate in [`crate::craft::ControlFrame::rotate`].
    const FULL: i32 = i16::MAX as i32;

    /// `rates` are pitch, yaw and roll, from -1 to 1.
    pub fn new(rates: [f32; 3]) -> Self {
        let mut packed = 0;
        for (axis, rate) in rates.into_iter().enumerate() {
            let most = Self::MOST[axis];
            let steps = (rate * most as f32).round() as i32;
            let steps = steps.clamp(-most, most) as u32;
            packed |= (steps & ((1 << Self::BITS[axis]) - 1)) << Self::SHIFT[axis];
        }
        Self(packed)
    }

    /// Pitch, yaw and roll, from -32,767 to 32,767.
    pub fn rates(self) -> [i16; 3] {
        std::array::from_fn(|axis| {
            let most = Self::MOST[axis];
            let unused = 32 - Self::BITS[axis];
            let steps = (self.0 >> Self::SHIFT[axis] << unused) as i32 >> unused;
            // One pattern of bits is a step below the lowest value.
            (steps.max(-most) * Self::FULL / most) as i16
        })
    }
}

impl Command {
    /// This command's view, view-state flags (`KEEP_OUT`, `LOWERED`, `EYES`)
    /// and selections (weapon, power, answer) with nothing moved or pressed:
    /// a seat that is there but sends nothing.
    #[inline]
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
    #[inline]
    pub fn other_mode(&mut self) {
        self.buttons |= buttons::ALT_ATTACK;
        self.holds |= holds::FEAT;
    }

    /// Whether this command holds an attack: [Attack], [Alt attack], a
    /// blaster's [Feat attack], or a bare-handed [Grab].
    #[inline]
    pub fn attacks(&self) -> bool {
        self.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
            || self.holds & (holds::FEAT | holds::GRAB) != 0
    }

    /// Lets go of every attack: [Attack] and [Alt attack], a blaster's
    /// [Feat attack], a bare-handed [Grab], and [Aim], which raises the gun.
    #[inline]
    pub fn drop_attacks(&mut self) {
        self.buttons &= !(buttons::ATTACK | buttons::ALT_ATTACK);
        self.holds &= !(holds::FEAT | holds::AIM | holds::GRAB);
    }

    /// Turns this command into a walk. It holds the walking button, and its
    /// axes are cut to the walk axis JA's client sends with it
    /// (`minds.tasks.walk_axis`). JA's movement lets the button go with
    /// fuller axes.
    #[inline]
    pub fn walk(&mut self) {
        self.walk_with_rules(&rules::DEFAULTS);
    }

    /// [`Self::walk`] reading a live [`rules::RuleBook`].
    #[inline]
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
    /// (`sim_world::muzzle::shot_muzzle`).
    pub const EYES: u16 = 1 << 10;
}
