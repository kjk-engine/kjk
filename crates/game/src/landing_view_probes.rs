//! Checks of what a player sees while the ship flies down to an area (`landing_view`). The sites are
//! those of KOTOR, and they do not need the game.

use sim::probe::{Checks, check};

use super::*;

const MASKED: &str = "kjk.space:site/dantooine_enclave";

/// When the ways of these checks begin.
const BEGIN_MS: u64 = 60_000;

/// The way to or from `site` after the share `over` of it.
fn on_the_way(site: &SiteDef, is_up: bool, over: f64) -> Way<'_> {
    let all = f64::from(site.record.least_ms);
    Way {
        site,
        descent: Descent {
            site: site.id,
            is_up,
            until_ms: BEGIN_MS + u64::from(site.record.least_ms),
        },
        now_ms: BEGIN_MS + (all * over) as u64,
        is_moored: false,
    }
}

fn site(universe: &UniverseCatalog) -> Result<&SiteDef, String> {
    let site = universe.site(sim::InternId::of(MASKED));
    let site = site.ok_or("the site is gone")?;
    match site.record.transition == TransitionKind::Masked && site.record.least_ms > 0 {
        true => Ok(site),
        false => Err("the site has another transition".into()),
    }
}

/// How high the player is above the planet on `way`, in kilometres.
fn high_km(universe: &UniverseCatalog, way: &Way<'_>) -> Result<f64, String> {
    let told = InGalaxy {
        spot: None,
        rot: sim::DetQuat::IDENTITY,
        galaxy_ms: 0,
    };
    let place = way.place(universe, 0, &told).ok_or("the way is nowhere")?;
    let Some(Spot::In { at_mm, .. }) = place.spot else {
        return Err("the way is between the stars".into());
    };
    let of = way.site.of;
    let middle = universe.place_mm(of, 0).ok_or("the planet is nowhere")?;
    let part = |axis: usize| ((at_mm[axis] - middle[axis]) as f64).powi(2);
    let away = (0..3).map(part).sum::<f64>().sqrt();
    Ok((away - universe.radius_mm(of) as f64) / 1e6)
}

/// The planet comes closer all the way down, and it goes away on the way up.
fn comes_down(universe: &UniverseCatalog) -> Result<String, String> {
    let site = site(universe)?;
    let radius_km = universe.radius_mm(site.of) as f64 / 1e6;
    let heights = |is_up: bool| -> Result<Vec<f64>, String> {
        let steps = (0..=20).map(|step| f64::from(step) / 20.0);
        (steps.map(|over| high_km(universe, &on_the_way(site, is_up, over)))).collect()
    };
    let (down, up) = (heights(false)?, heights(true)?);
    let falls = down.windows(2).all(|pair| pair[1] < pair[0]);
    let rises = up.windows(2).all(|pair| pair[1] > pair[0]);
    let ends = [down[0], down[20]];
    let right = (ends.iter().zip(RADII)).all(|(km, radii)| (km / radius_km - radii).abs() < 1e-3);
    check(
        falls && rises && right,
        format!(
            "the ship begins {:.0} km above the planet and ends {:.0} km above it. It falls all the way down: {falls}, and rises all the way up: {rises}",
            ends[0], ends[1]
        ),
    )
}

/// The air of the planet covers the view in the second half of the way. A station has no air.
fn air_covers(universe: &UniverseCatalog) -> Result<String, String> {
    let site = site(universe)?;
    let shares = [0.0, 0.5, 0.75, 1.0].map(|over| on_the_way(site, false, over).air(universe));
    let alphas = shares.map(|air| air.alpha);
    let look = universe.body(site.of).and_then(|body| {
        let look = universe.look(body.record.look.as_deref())?;
        Some(look.record.air_color)
    });
    let station = (universe.sites()).find(|site| universe.station(site.of).is_some());
    let station = station.ok_or("no station has an area")?;
    let black = on_the_way(station, false, 1.0).air(universe);
    // It never comes or goes at once, also when a frame takes long.
    let covered = shares[3];
    let mut air = Air::default();
    let mut frames = 0;
    while air != covered && frames < 1_000 {
        air = air.toward(Some(covered), 1.0 / 60.0);
        frames += 1;
    }
    let seconds = frames as f32 / 60.0;
    let clears = air.toward(None, 0.1);
    check(
        alphas[..2] == [0.0, 0.0]
            && (alphas[2] - 0.5).abs() < 0.01
            && alphas[3] == 1.0
            && look == Some(covered.color)
            && black.color == [0.0; 3]
            && (0.6..0.7).contains(&seconds)
            && clears.color == covered.color
            && (clears.alpha - 0.84).abs() < 0.001,
        format!(
            "the air covers {alphas:?} of the view at the beginning, after half of the way, after three quarters and at the end. It takes at least {seconds:.2} s to come. Above a station it is black: {}",
            black.color == [0.0; 3]
        ),
    )
}

/// The loading screen shows for a masked area only when the area is late.
fn loading_screen(universe: &UniverseCatalog) -> Result<String, String> {
    let masked = site(universe)?;
    let mut plain = masked.clone();
    plain.record.transition = TransitionKind::Loading;
    let late = |site, ms: u64| {
        let mut way = on_the_way(site, false, 1.0);
        way.now_ms += ms;
        way.shows_loading()
    };
    let shows = [
        on_the_way(masked, false, 0.0).shows_loading(),
        late(masked, LATE_MS),
        late(masked, LATE_MS + 1),
        on_the_way(&plain, false, 0.0).shows_loading(),
        on_the_way(&plain, true, 0.0).shows_loading(),
    ];
    check(
        shows == [false, false, true, true, false],
        format!(
            "the loading screen of a masked area shows at the beginning: {}, {LATE_MS} ms after its time: {}, and later: {}. That of another area shows from the beginning: {}, and not for a ship that takes off: {}",
            shows[0], shows[1], shows[2], shows[3], !shows[4]
        ),
    )
}

pub fn probes() -> Checks {
    let of = |probe: fn(&UniverseCatalog) -> Result<String, String>| {
        probe(&vehicle_fixtures::systems::kotor()?)
    };
    vec![
        (
            "the planet comes closer while the ship lands",
            of(comes_down),
        ),
        ("the air covers the view", of(air_covers)),
        ("the loading screen of a late area", of(loading_screen)),
    ]
}
