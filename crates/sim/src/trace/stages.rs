//! The fights that the probes of targeted blocks play (`duelling_probes::
//! targeted` in `sim_probes`), and the four that the reticule's probes draw
//! (`staged`).

use super::play;
use crate::Snapshot;

/// A duel under the Advanced rules with targeted blocks `flag`. Seat 0 is
/// a `kind` fighter at x=0. Seat 1 is a level 20 medium fighter at x=45
/// facing it, with the sheet keys `sheet` (`sheet 1 KEYS`). Seat 0 plays
/// `before` once. When `from` is set, seat 1 then holds block for 32 ticks
/// (256 ms, longer than a camera turn is kept, and two rounds of
/// `pressing`, so the blows meet seat 1 at the same point of its presses)
/// looking at seat 0 turned by `from`. Then seat 0 holds `swing`, while seat 1 blocks (`pressing`)
/// looking at seat 0 turned by `look`. Seat 1's camera turns on the first
/// tick of `pressing` from the look before it to `look`.
#[derive(Clone, Copy)]
pub struct Fight {
    pub flag: bool,
    pub kind: &'static str,
    pub sheet: &'static str,
    pub before: &'static str,
    pub from: Option<&'static str>,
    pub swing: &'static str,
    pub look: &'static str,
}

/// A fight with targeted blocks on, a medium seat 0 swinging from the
/// blocker's left, and the blocker looking straight at the attacker, never
/// turning while it holds block.
pub const FIGHT: Fight = Fight {
    flag: true,
    kind: "medium",
    sheet: "",
    before: "",
    from: None,
    swing: SWING_FROM_LEFT,
    look: CENTRE,
};

/// The fight `FIGHT` with seat 0 a staff fighter that crouches and swings
/// while running forward, which plays a spin attack.
pub const SPIN: Fight = Fight {
    kind: "staff",
    before: "tick 20 u0=-1\n",
    swing: "b0=attack f0=1 u0=-1",
    ..FIGHT
};

/// Seat 0's keys for a swing from the right to the left of the attacker,
/// from seat 1's left (`A_R2L`).
pub const SWING_FROM_LEFT: &str = "b0=attack r0=-1";
/// Seat 1's look turned 15 degrees to the left of seat 0, to the right, or
/// not at all.
pub const LEFT: &str = "t1=15";
pub const RIGHT: &str = "t1=-15";
pub const CENTRE: &str = "";

impl Fight {
    pub fn text(self) -> String {
        let flag = on_off(self.flag);
        let from = (self.from).map_or(String::new(), |from| {
            format!("tick 32 h1=block s1=0 {from}\n")
        });
        format!(
            "scenario probe\nrules advanced\nseed 7\ntargeted {flag}\n\
             fighter 0 {} x=0 defence=2 tiers=2 fp=100 hp=40000\n\
             fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=40000\n\
             sheet 1 level=20 {}\nbegin\ntick 1 b0=attack b1=attack\ntick 60\n{}{from}{}",
            self.kind,
            self.sheet,
            self.before,
            pressing(1, 0, self.swing, self.look)
        )
    }
}

/// The keys of 30 rounds in which seat `blocker` holds block and presses
/// attack afresh every 16 ticks, more often than its perfect window lasts,
/// while the other seats press `others`. The blocker looks at seat `at`,
/// turned by `look`.
pub fn pressing(blocker: u8, at: u8, others: &str, look: &str) -> String {
    let held = format!("{others} h{blocker}=block s{blocker}={at} {look}");
    format!("tick 15 {held} b{blocker}=attack\ntick 1 {held}\n").repeat(30)
}

/// The scenario's word for targeted blocks `flag` (`targeted on|off`).
pub fn on_off(flag: bool) -> &'static str {
    if flag { "on" } else { "off" }
}

/// A fight staged for the reticule's probes (`staged`).
#[derive(Clone, Copy, Debug)]
pub enum Stage {
    /// Seat 0 swings from seat 1's left, and seat 1 turned its camera to
    /// the left as it raised its guard.
    TurnedLeft,
    /// Seat 0 swings from seat 1's left, and seat 1 has not turned its
    /// camera since it raised its guard.
    Unturned,
    /// Seat 0 plays a spin attack, which has no side, and seat 1 turned its
    /// camera to the left as it raised its guard.
    Spin,
    /// The fight `TurnedLeft` in the player restrict mode, in which seat 0
    /// cannot attack.
    Restricted,
}

/// The ticks of the fight `stage`, in which seat 1 holds block while seat 0
/// swings. The reticule's probes read the view from these snapshots.
pub fn staged(stage: Stage) -> Result<Vec<Snapshot>, String> {
    let fight = match stage {
        Stage::TurnedLeft => Fight {
            look: LEFT,
            ..FIGHT
        },
        Stage::Unturned => FIGHT,
        Stage::Spin => Fight { look: LEFT, ..SPIN },
        Stage::Restricted => Fight {
            look: LEFT,
            before: "restrict on\n",
            ..FIGHT
        },
    };
    play(&fight.text())
}
