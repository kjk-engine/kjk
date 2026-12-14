//! Saber rule-set selector, bounce pace, and session [`Rules`] ECS resource.

use bevy_ecs::prelude::*;
use sim_core::wire::{ByteReader, DecodeError, Writer};

/// Which rules the blades play by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SaberRules {
    /// JA's.
    #[default]
    Ja = 0,
    /// kjk's own Advanced rules (formerly "MDA"). Its number stays 2: 1 was
    /// the plain duel mode's (MD), read as this one.
    DuelAdvanced = 2,
}

impl SaberRules {
    /// Every value a menu offers, in its order.
    pub const ALL: [SaberRules; 2] = [SaberRules::Ja, SaberRules::DuelAdvanced];

    /// The short name a flag, a setting or a report uses.
    #[inline]
    pub fn name(self) -> &'static str {
        match self {
            SaberRules::Ja => "ja",
            SaberRules::DuelAdvanced => "advanced",
        }
    }

    /// The name a menu shows.
    #[inline]
    pub fn title(self) -> &'static str {
        match self {
            SaberRules::Ja => "Jedi Academy",
            SaberRules::DuelAdvanced => "Advanced",
        }
    }

    /// The names the Advanced rules had before they were kjk's own: Movie
    /// Duels' advanced mode ("mda") and its plain mode ("md").
    pub const RETIRED_NAMES: &'static [&'static str] = &["mda", "md"];

    /// The rules named `name`, in any case. The Advanced rules answer to
    /// their retired names too.
    pub fn named(name: &str) -> Option<SaberRules> {
        let is = |wanted: &str| name.eq_ignore_ascii_case(wanted);
        SaberRules::ALL
            .into_iter()
            .find(|rules| is(rules.name()))
            .or_else(|| {
                SaberRules::RETIRED_NAMES
                    .iter()
                    .any(|old| is(old))
                    .then_some(SaberRules::DuelAdvanced)
            })
    }

    /// The Advanced rules as a whole. A site that asks one narrower question
    /// calls the method below that names it.
    #[inline]
    pub fn duel(self) -> bool {
        self != SaberRules::Ja
    }

    /// Whether a fighter has a block button. A held block raises a guard,
    /// turns blows and bolts, and makes the fighter's own swing harmless
    /// (`docs/SABER-RULES.md` section 2).
    #[inline]
    pub fn block_button(self) -> bool {
        self.duel()
    }

    /// Whether a block can be perfect, with its window, its parry and its
    /// slowed world (`docs/SABER-RULES.md` section 3).
    #[inline]
    pub fn perfect_blocks(self) -> bool {
        self.duel()
    }

    /// Whether every fighter has one bar of block points, which a player
    /// reads as Stamina. Moves, blocks and kicks spend it, it refills, and a
    /// fighter whose bar ran out is tired (`docs/SABER-RULES.md` section 1).
    #[inline]
    pub fn block_points(self) -> bool {
        self.duel()
    }

    /// Whether a swing that meets a blade is decided by the exchange: the
    /// block states, the bounces, the mishaps and a lock's super break
    /// (`docs/SABER-RULES.md` sections 4, 5 and 8).
    #[inline]
    pub fn blade_exchange(self) -> bool {
        self.duel()
    }

    /// Whether attacks follow the Advanced attack rules: fakes, the second
    /// blade's own attack, a swing's start time, chained punches and a
    /// broken staff (`docs/SABER-RULES.md` sections 6 and 9.1).
    #[inline]
    pub fn duel_attacks(self) -> bool {
        self.duel()
    }

    /// Whether the kick key kicks with a weapon in hand and grabs work
    /// (`docs/SABER-RULES.md` section 9.2).
    #[inline]
    pub fn duel_kicks(self) -> bool {
        self.duel()
    }

    /// Whether a bolt meets a blade by the Jedi Defense feat and its arc
    /// (`docs/SABER-RULES.md` section 7).
    #[inline]
    pub fn bolt_blocks(self) -> bool {
        self.duel()
    }

    /// Whether enemies fight at the Advanced pace: chain limits, Force
    /// powers only between exchanges, and the choice of a gun target
    /// (`docs/SABER-RULES.md` section 10).
    #[inline]
    pub fn paced_enemies(self) -> bool {
        self.duel()
    }

    /// Whether fighters with a lit blade stand, walk and guard in their
    /// stance sets (`docs/SKELETON.md`, "Stance sets").
    #[inline]
    pub fn stance_sets(self) -> bool {
        self.duel()
    }

    /// Whether targeted blocks apply under these rules when the session's
    /// flag is `flag`: only where blocks can be perfect, with the flag set.
    #[inline]
    pub fn targeted(self, flag: bool) -> bool {
        self.perfect_blocks() && flag
    }

    /// The next rules in a menu's cycle.
    pub fn next(self) -> SaberRules {
        let at = SaberRules::ALL
            .iter()
            .position(|&rules| rules == self)
            .unwrap_or(0);
        SaberRules::ALL[(at + 1) % SaberRules::ALL.len()]
    }

    #[inline]
    pub fn encode(self, out: &mut Writer) {
        out.u8(self as u8);
    }

    #[inline]
    pub fn decode(input: &mut ByteReader) -> Result<SaberRules, DecodeError> {
        let at = input.at();
        match input.u8()? {
            0 => Ok(SaberRules::Ja),
            // 1 was Movie Duels' plain mode (MD), no longer offered.
            1 | 2 => Ok(SaberRules::DuelAdvanced),
            _ => Err(input.invalid("saber rules", at)),
        }
    }
}

/// Why a reaction move plays, for the bounce paces
/// (`rules::duel::speed::BOUNCES`): none, or one of its entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DuelPace {
    #[default]
    Own = 0,
    Blocked,
    Parried,
    Staggered,
    Perfect,
}

impl DuelPace {
    pub const ALL: [DuelPace; 5] = [
        DuelPace::Own,
        DuelPace::Blocked,
        DuelPace::Parried,
        DuelPace::Staggered,
        DuelPace::Perfect,
    ];
}

impl std::fmt::Display for SaberRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for SaberRules {
    type Err = String;

    fn from_str(name: &str) -> Result<SaberRules, String> {
        SaberRules::named(name).ok_or_else(|| format!("{name}: not ja or advanced"))
    }
}

/// The rules the blades play by (`Snapshot::saber_rules`), the session's,
/// and whether the session chose targeted blocks
/// (`Snapshot::targeted_blocks`).
#[derive(Resource, Default, Clone, Copy)]
pub struct Rules(pub SaberRules, pub bool);

impl Rules {
    /// Whether targeted blocks apply (`SaberRules::targeted`).
    #[inline]
    pub fn targeted(self) -> bool {
        self.0.targeted(self.1)
    }
}
