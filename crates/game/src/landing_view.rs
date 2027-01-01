//! What a player sees while the ship flies down to an area or takes off from it.
//!
//! The ship rests in a cell of its own during that time (`sim::universe_landing`), and nobody
//! tells where that cell is. So the view works it out from the time that is left. The ship is on
//! the side of the planet where ships arrive, and it gets lower until the way is over.
//!
//! The record of the area says what the player sees (`TransitionKind`). With `masked` the planet
//! grows, and then its air covers the view. The area comes out of that air when the character is
//! there. The loading screen shows only when the area comes too late. With `loading` the loading
//! screen shows from the start.

use bevy::prelude::*;
use sim::travel::{Descent, Travel};
use sim::{InGalaxy, Snapshot};
use space_api::records::TransitionKind;
use space_api::{SiteDef, Spot, UniverseCatalog};

use crate::sim_host::{OwnView, SceneSwap};
use crate::space_view::world_around;
use crate::teardown::SessionResources;

/// How high the ship is above a planet when the way down begins and when it ends, in radii of
/// the planet.
const RADII: [f64; 2] = [0.25, 0.01];

/// The same above a station, in millimetres.
const STATION_MM: [f64; 2] = [5_000_000.0, 300_000.0];

/// The share of the way after which the air begins to cover the view.
const AIR_FROM: f32 = 0.5;

/// How fast the air comes and goes at most, in shares of the view per second.
const AIR_PER_S: f32 = 1.6;

/// How late the area can be before the loading screen shows, in milliseconds. The host looks once
/// a second whether a ship can land.
const LATE_MS: u64 = 1_500;

/// The way of the player's ship between space and an area.
#[derive(Clone, Copy)]
pub(crate) struct Way<'a> {
    site: &'a SiteDef,
    descent: Descent,
    now_ms: u64,
    /// The story of the game has the ship at the area. Its pilot sees the planet from close by.
    is_moored: bool,
}

/// The way on which the ship in `snapshot` is. The cell of such a ship has no other ship that
/// does something else.
pub(crate) fn way<'a>(snapshot: &Snapshot, universe: &'a UniverseCatalog) -> Option<Way<'a>> {
    let (descent, is_moored) =
        (snapshot.crafts.iter()).find_map(|(_, craft)| match craft.travel {
            Some(Travel::Descent(descent)) => Some((descent, false)),
            // It is where a ship is that begins to take off.
            Some(Travel::Moored(site)) => {
                let descent = Descent {
                    site,
                    is_up: true,
                    until_ms: u64::MAX,
                };
                Some((descent, true))
            }
            _ => None,
        })?;
    Some(Way {
        site: universe.site(descent.site)?,
        descent,
        now_ms: snapshot.time_ms,
        is_moored,
    })
}

/// The area whose loading screen shows, because the player's ship flies down to it.
pub(crate) fn loading(own: &OwnView, level: &sim::Level) -> Option<String> {
    let (snapshot, _) = world_around(own, level)?;
    let way = way(snapshot, level.universe())?;
    (way.shows_loading()).then(|| way.site.area.to_ascii_lowercase())
}

impl Way<'_> {
    fn is_masked(&self) -> bool {
        self.site.record.transition == TransitionKind::Masked
    }

    fn shows_loading(&self) -> bool {
        let is_late = self.now_ms > self.descent.until_ms.saturating_add(LATE_MS);
        !self.descent.is_up && (!self.is_masked() || is_late)
    }

    /// How far down the ship is, from 0 in space to 1 at the area.
    fn down(&self) -> f32 {
        let left = self.descent.until_ms.saturating_sub(self.now_ms);
        let over = match self.site.record.least_ms {
            0 => 1.0,
            all => 1.0 - (left as f32 / all as f32).min(1.0),
        };
        if self.descent.is_up { 1.0 - over } else { over }
    }

    /// From where the player sees the sky.
    pub(crate) fn place(
        &self,
        universe: &UniverseCatalog,
        galaxy_ms: u64,
        told: &InGalaxy,
    ) -> Option<InGalaxy> {
        let of = self.site.of;
        let middle = universe.place_mm(of, galaxy_ms)?;
        let out = universe.way_out(of, galaxy_ms)?;
        let radius = universe.radius_mm(of) as f64;
        let [from, to] = match radius > 0.0 {
            true => RADII.map(|radii| radii * radius),
            false => STATION_MM,
        };
        let away = radius + from + (to - from) * f64::from(self.down());
        Some(InGalaxy {
            spot: Some(Spot::In {
                system: universe.place(of)?.system,
                at_mm: std::array::from_fn(|axis| middle[axis] + (out[axis] * away) as i64),
            }),
            galaxy_ms,
            ..*told
        })
    }

    /// The colour of the air, and how much of the view it covers. A place without air is black.
    fn air(&self, universe: &UniverseCatalog) -> Air {
        let body = universe.body(self.site.of);
        let look = body.and_then(|body| universe.look(body.record.look.as_deref()));
        let color = look
            .filter(|look| look.record.air_km > 0.0)
            .map_or([0.0; 3], |look| look.record.air_color);
        let share = ((self.down() - AIR_FROM) / (1.0 - AIR_FROM)).clamp(0.0, 1.0);
        Air {
            color,
            alpha: share * share * (3.0 - 2.0 * share),
        }
    }
}

/// The air that covers the view (`fade_view` draws it).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Air {
    pub(crate) color: [f32; 3],
    /// From 0, where the view is clear, to 1.
    pub(crate) alpha: f32,
}

impl Air {
    /// The air after `seconds`, when it is to be `next`. What is seen changes only slowly.
    fn toward(self, next: Option<Air>, seconds: f32) -> Air {
        let color = next.map_or(self.color, |next| next.color);
        let alpha = next.map_or(0.0, |next| next.alpha);
        let step = AIR_PER_S * seconds;
        Air {
            color,
            alpha: self.alpha + (alpha - self.alpha).clamp(-step, step),
        }
    }
}

pub(crate) struct LandingViewPlugin;

impl Plugin for LandingViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_session_resource::<Air>().add_systems(
            Update,
            cover
                .in_set(crate::crafts_around::CraftViews)
                .before(crate::fade_view::FadeSet)
                .run_if(resource_exists::<OwnView>)
                .run_if(resource_exists::<SceneSwap>),
        );
    }
}

fn cover(mut air: ResMut<Air>, time: Res<Time>, own: Res<OwnView>, swap: Res<SceneSwap>) {
    let universe = swap.level.universe();
    let next = world_around(&own, &swap.level)
        .and_then(|(snapshot, _)| way(snapshot, universe))
        .filter(|way| way.is_masked() && !way.is_moored)
        .map(|way| way.air(universe));
    let now = air.toward(next, time.delta_secs());
    if *air != now {
        *air = now;
    }
}

#[cfg(feature = "probes")]
#[path = "landing_view_probes.rs"]
pub mod probes;
