//! Capability flags that name which engine stages a combat mode replaces and
//! which client parts it provides.

/// A set of the things a combat mode replaces or provides.
///
/// The first five flags name engine simulation capabilities (`[sim].replaces`).
/// The last four flags name client parts (`[client].provides`). The engine
/// checks these capabilities, and never a mode's identifier, to decide what to
/// turn off while a mode is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModeCaps(u16);

impl ModeCaps {
    /// The empty set.
    pub const NONE: ModeCaps = ModeCaps(0);
    /// `"combat.action"`: the game's own firing, lightsaber, strike, grapple
    /// and projectile stages.
    pub const COMBAT_ACTION: ModeCaps = ModeCaps(1);
    /// `"decide.combat_ai"`: the game's own choice of combat targets and
    /// combat pacing for computer-controlled characters.
    pub const COMBAT_AI: ModeCaps = ModeCaps(1 << 1);
    /// `"force.cast"`: Force casting from the real-time Force buttons, the
    /// power wheel and the action bar, and the upkeep of real-time channels
    /// and toggled powers.
    pub const FORCE_CAST: ModeCaps = ModeCaps(1 << 2);
    /// `"rules.kotor"`: the rules that the real-time mode changes on
    /// purpose. While a mode replaces them, the engine uses the original rule
    /// of the game that is running.
    pub const RULES_KOTOR: ModeCaps = ModeCaps(1 << 3);
    /// `"items.combat"`: readying and throwing grenades, setting mines, and
    /// the quick use of medpacs, stims, shields, grenades and mines.
    pub const ITEMS_COMBAT: ModeCaps = ModeCaps(1 << 4);
    /// `"ui.kotor_hud"`: KOTOR's HUD, with the action bar, the target menu,
    /// KOTOR's banners and the solo button.
    pub const KOTOR_HUD: ModeCaps = ModeCaps(1 << 8);
    /// `"input.kotor_controls"`: KOTOR's controls, with strafe keys that turn
    /// the camera, target cycling, camera pan, the pause key as a toggle and
    /// KOTOR's gamepad layout.
    pub const KOTOR_CONTROLS: ModeCaps = ModeCaps(1 << 9);
    /// `"camera.kotor_rig"`: the engine's KOTOR camera rig.
    pub const KOTOR_RIG: ModeCaps = ModeCaps(1 << 10);
    /// `"cursor.free"`: a free mouse pointer in place of the real-time
    /// crosshair.
    pub const FREE_CURSOR: ModeCaps = ModeCaps(1 << 11);

    /// Every capability with its name in `mod.toml`. The first five are
    /// engine stages (`[sim].replaces`). The last four are client parts
    /// (`[client].provides`).
    pub const NAMED: [(ModeCaps, &'static str); 9] = [
        (ModeCaps::COMBAT_ACTION, "combat.action"),
        (ModeCaps::COMBAT_AI, "decide.combat_ai"),
        (ModeCaps::FORCE_CAST, "force.cast"),
        (ModeCaps::RULES_KOTOR, "rules.kotor"),
        (ModeCaps::ITEMS_COMBAT, "items.combat"),
        (ModeCaps::KOTOR_HUD, "ui.kotor_hud"),
        (ModeCaps::KOTOR_CONTROLS, "input.kotor_controls"),
        (ModeCaps::KOTOR_RIG, "camera.kotor_rig"),
        (ModeCaps::FREE_CURSOR, "cursor.free"),
    ];

    /// The capability with the name `name` in `mod.toml`.
    pub fn named(name: &str) -> Option<ModeCaps> {
        Self::NAMED
            .iter()
            .find(|(_, named)| *named == name)
            .map(|(caps, _)| *caps)
    }

    /// The names of the capabilities in this set, in the order of `NAMED`.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::NAMED
            .into_iter()
            .filter(move |(caps, _)| self.contains(*caps))
            .map(|(_, name)| name)
    }

    /// The capabilities in this set or in `other`.
    #[inline]
    pub const fn union(self, other: ModeCaps) -> ModeCaps {
        ModeCaps(self.0 | other.0)
    }

    /// The capabilities in both this set and `other`.
    #[inline]
    pub const fn common(self, other: ModeCaps) -> ModeCaps {
        ModeCaps(self.0 & other.0)
    }

    /// Whether this set holds every capability of `other`, which is not
    /// empty.
    #[inline]
    pub const fn contains(self, other: ModeCaps) -> bool {
        other.0 != 0 && self.0 & other.0 == other.0
    }

    /// The set without the capabilities of `other`.
    #[inline]
    pub const fn without(self, other: ModeCaps) -> ModeCaps {
        ModeCaps(self.0 & !other.0)
    }

    /// Whether the set is empty.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for ModeCaps {
    type Output = ModeCaps;

    #[inline]
    fn bitor(self, other: ModeCaps) -> ModeCaps {
        self.union(other)
    }
}

impl std::ops::BitOrAssign for ModeCaps {
    #[inline]
    fn bitor_assign(&mut self, other: ModeCaps) {
        *self = self.union(other);
    }
}
