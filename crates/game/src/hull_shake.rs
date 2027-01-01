//! The view shakes when a hit damages the hull of the ship or the vehicle around the player.
//!
//! The player sits in a seat of it or walks about in the room inside of it. The simulation of a
//! room knows nothing of hits on the ship. The player's game has the snapshot of the cell in which
//! the ship flies, so it sees there how many points the hull has lost.
//!
//! A hit that only a shield absorbs shakes nothing. The option "Combat camera shake" turns this off.

use bevy::prelude::*;
use bevy::time::Real;
use sim::{Level, SimId, Snapshot};

use crate::script_fx::Shake;
use crate::ship_inside;
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};
use crate::teardown::SessionResources;
use crate::vehicle_use::VehicleUse;

/// How long the view shakes after a hit, in milliseconds of real time.
const SHAKES_MS: u64 = 350;
/// The strongest shake, which is as strong as that of a perfect block, and the weakest one.
const MOST: f32 = 2.0;
const LEAST: f32 = 0.5;
/// A hit that takes this part of a whole hull shakes the view the most.
const HARD_HIT: f32 = 0.1;
/// When the world jumps by more than this, for example because a save was loaded, a hull with
/// fewer points was not hit. In milliseconds.
const JUMPS_MS: u64 = 1_000;

/// The shake after the last hit on the hull around the player, by the real clock.
#[derive(Resource, Debug, Default)]
pub struct HullShake(pub Option<Shake>);

/// The hull around the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hull {
    of: SimId,
    points: i32,
    /// How many points it has when it is whole.
    whole: i32,
}

/// The hull as it was in the last frame, and the time of the world then.
#[derive(Resource, Debug, Default)]
struct Felt(Option<(Hull, u64)>);

impl Felt {
    /// How strong the view shakes, from the points that the hull lost since the last frame.
    fn note(&mut self, now: Option<Hull>, time_ms: u64) -> Option<f32> {
        let before = std::mem::replace(&mut self.0, now.map(|hull| (hull, time_ms)));
        let ((was, then_ms), now) = (before?, now?);
        let goes_on = time_ms
            .checked_sub(then_ms)
            .is_some_and(|ms| ms <= JUMPS_MS);
        let lost = was.points.saturating_sub(now.points);
        if was.of != now.of || !goes_on || lost <= 0 || now.whole <= 0 {
            return None;
        }
        let share = lost as f32 / now.whole as f32;
        Some((share / HARD_HIT * MOST).clamp(LEAST, MOST))
    }
}

/// The hull of the ship around the room in which the player is, or of the vehicle `seat` in which
/// the player sits. A creature that somebody rides has none.
fn hull_around(
    level: &Level,
    snapshot: &Snapshot,
    own: Option<&OwnView>,
    seat: Option<SimId>,
) -> Option<Hull> {
    let around = own.and_then(|own| ship_inside::around(own, level));
    let (of, craft) = around.or_else(|| {
        let of = seat?;
        let nth = (snapshot.crafts).binary_search_by_key(&of, |(id, _)| *id);
        Some((of, snapshot.crafts[nth.ok()?].1.clone()))
    })?;
    let vehicle = level.vehicles().vehicle(craft.body?.class)?;
    Some(Hull {
        of,
        points: craft.systems?.hull,
        whole: vehicle.record.hull_points,
    })
}

fn feel(
    (presented, swap): (Res<PresentedSnapshot>, Res<SceneSwap>),
    (own, used): (Option<Res<OwnView>>, Option<Res<VehicleUse>>),
    real: Res<Time<Real>>,
    mut felt: ResMut<Felt>,
    mut shake: ResMut<HullShake>,
) {
    let snapshot = presented.0.current();
    let seat = used.and_then(|used| Some(used.seated?.vehicle));
    let hull = hull_around(&swap.level, snapshot, own.as_deref(), seat);
    if let Some(scale) = felt.note(hull, snapshot.time_ms) {
        shake.0 = Some(Shake {
            from: real.elapsed().as_millis() as u64,
            total: SHAKES_MS,
            scale,
        });
    }
}

pub struct HullShakePlugin;

impl Plugin for HullShakePlugin {
    fn build(&self, app: &mut App) {
        app.init_session_resource::<HullShake>()
            .init_session_resource::<Felt>()
            .add_systems(
                Update,
                feel.in_set(crate::crafts_around::CraftViews)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .run_if(resource_exists::<SceneSwap>),
            );
    }
}

/// Checks of the shake (`kjk sim probes`, group "hull shake").
#[cfg(feature = "probes")]
pub mod probes {
    use std::sync::Arc;

    use sim::probe::{Checks, check};
    use vehicle_fixtures::Drive;

    use super::{Felt, HARD_HIT, Hull, LEAST, MOST, SimId, Snapshot, hull_around};

    /// A ship in flight is hit. The pilot in the seat and somebody in the room of the ship feel
    /// the same.
    fn seat_and_room() -> Result<String, String> {
        let mut drive = Drive::flying()?;
        let (body, ship) = (drive.body()?, drive.vehicle());
        let room = (drive.level().inside_of(body.class)).ok_or("the ship has no room")?;
        let whole = drive.snapshot()?;
        let nobody = Arc::new(Snapshot {
            crafts: Vec::new(),
            entities: Vec::new(),
            ..whole.clone()
        });
        let after = |lost: i32| {
            let mut hit = whole.clone();
            let craft = hit.crafts.iter_mut().find(|(id, _)| *id == ship);
            if let Some(systems) = craft.and_then(|(_, craft)| craft.systems.as_mut()) {
                systems.hull -= lost;
            }
            hit
        };
        let in_seat = |world: &Snapshot| hull_around(drive.level(), world, None, Some(ship));
        let in_room = |world: &Snapshot| {
            let around = Arc::new(world.clone());
            let own = crate::ship_inside::view_from_room(around, Arc::clone(&nobody), ship)?;
            hull_around(&room, &nobody, Some(&own), None)
        };
        let points = in_seat(&whole).ok_or("the ship has no hull")?.whole;
        let hard = after((points as f32 * HARD_HIT) as i32 + 2);
        let sees = |hull: &dyn Fn(&Snapshot) -> Option<Hull>| {
            let mut felt = Felt::default();
            [&whole, &whole, &after(1), &hard, &hard]
                .map(|world| felt.note(hull(world), whole.time_ms))
        };
        let (seat, inside) = (sees(&in_seat), sees(&in_room));
        let on_foot = hull_around(drive.level(), &whole, None, None);
        check(
            seat == [None, None, Some(LEAST), Some(MOST), None]
                && inside == seat
                && on_foot.is_none(),
            format!(
                "a hull of {points} points that loses 1 point and then a tenth of them: in the seat {seat:?}, and in the room {inside:?}"
            ),
        )
    }

    /// A repair, another ship and a world that jumps to another time shake nothing.
    fn no_hits() -> Result<String, String> {
        let hull = |of: u32, points: i32| {
            let of = SimId(of);
            let whole = 1_000;
            Some(Hull { of, points, whole })
        };
        let after = |now, time_ms| {
            let mut felt = Felt::default();
            felt.note(hull(1, 500), 5_000);
            felt.note(now, time_ms)
        };
        let hit = after(hull(1, 450), 5_016);
        let others = [
            after(hull(1, 600), 5_016),
            after(hull(2, 100), 5_016),
            after(hull(1, 100), 90_000),
            after(hull(1, 100), 200),
            after(None, 5_016),
        ];
        check(
            hit == Some(1.0) && others == [None; 5],
            format!(
                "a hit of a twentieth of the hull shakes by {hit:?}. A repair, another ship, a later and an earlier world and no ship: {others:?}"
            ),
        )
    }

    pub fn probes() -> Checks {
        vec![
            ("a hit is felt in the seat and in the room", seat_and_room()),
            ("what is no hit shakes nothing", no_hits()),
        ]
    }
}
