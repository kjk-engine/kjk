//! The captain of a large ship.
//!
//! The captain looks for the nearest enemy and orders the helm to keep one side of the
//! ship to it, at a distance that suits the guns. The gunners of the turrets do the rest.
//! A captain in a squad attacks whom the squad picks, and otherwise flies in its place of
//! the formation.

use sim_core::SimRng;
use sim_core::math::dot;
use sim_core::quat::cross;
use sim_world::craft::{Course, CraftPilot, Helm, HelmSide, triggers, vehicle_buttons};
use vehicle_api::{ModelKey, PilotModel, PilotView, SeenCraft, Steering, apart};

use crate::flying::{Hand, in_formation, length, prey};
use crate::helm::{AVOID, SETTLE, TURN_SHARE, by_order};

/// Commands a large ship: `model = "captain"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Captain;

/// The places of the numbers in [`Captain::KEYS`].
mod key {
    pub const SIGHT: usize = 0;
    pub const KEEP: usize = 1;
    pub const SIDE: usize = 2;
    pub const SPEED: usize = 3;
    pub const TURN_SHARE: usize = 4;
    pub const SETTLE: usize = 5;
    pub const AVOID: usize = 6;
    pub const CHAFF: usize = 7;
    pub const COUNT: usize = 8;
}

/// The words of the field `side`. The others are the sides of [`HelmSide::ALL`].
const SIDES: [&str; 5] = ["broadside", "front", "left", "right", "rear"];

/// What the captain does now ([`CraftPilot::mode`]).
mod mode {
    /// There is no enemy. The ship stops.
    pub const WAIT: u8 = 0;
    /// The ship flies to its place in the formation and stays there.
    pub const FORM_UP: u8 = 1;
    /// The ship keeps a side to its target: the first one of `HelmSide::ALL`. The numbers
    /// after it are the other sides.
    pub const KEEP: u8 = 2;
}

/// The guns in the bow fire when the target is this many degrees away from its direction
/// at most.
const BOW_DEG: f32 = rules::vehicles::pilots::BOW_DEG;

impl Captain {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::with(
            "sight_m",
            12_000.0,
            [100.0, 100_000.0],
            "How far away the captain sees an enemy.",
        ),
        ModelKey::with(
            "keep_m",
            3_000.0,
            [50.0, 60_000.0],
            "How far away from the enemy the ship stays.",
        ),
        ModelKey::choice(
            "side",
            &SIDES,
            "Which side of the ship points at the enemy. `broadside` is the left or the right one, whichever needs the shorter turn.",
        ),
        ModelKey::with(
            "speed_share",
            0.5,
            [0.0, 1.0],
            "How fast the ship flies around the enemy, as a share of its top speed. It flies faster while it is out of place.",
        ),
        TURN_SHARE,
        SETTLE,
        AVOID,
        ModelKey::with(
            "chaff_m",
            1_000.0,
            [0.0, 10_000.0],
            "The captain drops chaff when a missile that follows the ship is closer than this.",
        ),
    ];

    /// Which side points at `target`.
    fn side(view: &PilotView<'_>, target: &SeenCraft<'_>) -> HelmSide {
        let asked = (view.numbers[key::SIDE] as usize).checked_sub(1);
        if let Some(side) = asked.and_then(|nth| HelmSide::ALL.get(nth)) {
            return *side;
        }
        let own = &view.own.body;
        let way = target.body.pos.minus(own.pos).map(f64::from);
        // Where the nose points when the left side points at the target.
        let along = cross(way, own.rot.turn_f32([0.0, 0.0, 1.0]).map(f64::from));
        let nose = own.rot.turn_f32([1.0, 0.0, 0.0]);
        match dot(along.map(|part| part as f32), nose) >= 0.0 {
            true => HelmSide::Left,
            false => HelmSide::Right,
        }
    }
}

impl PilotModel for Captain {
    fn id(&self) -> &'static str {
        "captain"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn looks_ahead_s(&self, numbers: &[f32]) -> f32 {
        numbers[key::AVOID]
    }

    fn plan(&self, pilot: &mut CraftPilot, view: &PilotView<'_>, _: &mut SimRng) {
        let Some(target) = prey(view, pilot.target, view.numbers[key::SIGHT]) else {
            pilot.target = None;
            pilot.mode = match view.orders.place {
                Some(_) => mode::FORM_UP,
                None => mode::WAIT,
            };
            return;
        };
        // The captain keeps the side as long as the target is the same one.
        if pilot.target != Some(target.id) || pilot.mode < mode::KEEP {
            pilot.mode = mode::KEEP + Self::side(view, target) as u8;
        }
        pilot.target = Some(target.id);
    }

    fn steer(&self, pilot: &CraftPilot, view: &PilotView<'_>) -> Steering {
        let n = view.numbers;
        let hand = Hand {
            turn_share: n[key::TURN_SHARE],
            avoid_s: n[key::AVOID],
            target: pilot.target,
        };
        let side = (pilot.mode.checked_sub(mode::KEEP))
            .and_then(|nth| HelmSide::ALL.get(usize::from(nth)));
        let mut steering = Steering::default();
        if let (Some(side), Some(to)) = (side, pilot.target) {
            let helm = Helm {
                course: Course::Keep {
                    to,
                    side: *side,
                    far_m: n[key::KEEP] as u16,
                },
                speed: (n[key::SPEED] * 255.0) as u8,
                is_let_go: true,
            };
            steering.control = by_order(&helm, view, &hand, n[key::SETTLE]);
            if let Some((_, button)) = view.locked.filter(|(on, _)| *on == to) {
                steering.fires = button;
            }
            // The guns that cannot turn fire when the bow points at the target.
            let nose = view.own.body.rot.turn_f32([1.0, 0.0, 0.0]);
            let is_ahead = |way| {
                let reaches = view.guns.is_some_and(|guns| length(way) <= guns.reach_m);
                reaches && apart(nose, way) <= BOW_DEG
            };
            let way = (view.craft(to)).map(|to| to.body.pos.minus(view.own.body.pos));
            if way.is_some_and(is_ahead) {
                steering.fires |= triggers::FIRST;
            }
        } else if let (mode::FORM_UP, Some(place)) = (pilot.mode, view.orders.place) {
            steering.control = in_formation(view, &place, &hand);
        }
        if (view.missile_m).is_some_and(|far| far < n[key::CHAFF]) {
            steering.control.buttons |= vehicle_buttons::COUNTERMEASURES;
        }
        steering
    }
}
