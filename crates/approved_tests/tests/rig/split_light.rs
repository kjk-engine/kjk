//! The split light (`game::split_light`): an index of sets reads and a broken
//! one is refused, the light a bake was made for takes every set once, a sun
//! between two baked places takes a share of both, clouds and the sky change
//! only their own sets, the sets add up to linear light with the suns' reach
//! blended and the direction of the brighter light, and only the owner's light
//! reaches the sets.
//!
//! Proposed 2026-12-28, awaiting approval. Built only with `--features rig`,
//! as it reads the game's library.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::lightmap;
use bevy::math::{Quat, Vec3};
use kjk_game::placeable_light::BakedPlaceable;
use kjk_game::sky_now::{Clouds, SceneSky, SkyNow, Sun, Suns};
use kjk_game::split_light::{Index, Share, Sum, Texels, add_placeables, still_shows};
use kjk_game::stored_fill::{GAIN, GAMMA, level_of, linear_of};

const DAY: &str = r#"
[[set]]
name = "low"
kind = "suns"
[[set.sun]]
toward = [1.0, 0.0, 0.0]
colour = [1.0, 0.8, 0.6]
[[set]]
name = "middle"
kind = "suns"
[[set.sun]]
toward = [0.7071068, 0.0, 0.7071068]
colour = [1.0, 0.8, 0.6]
[[set]]
name = "high"
kind = "suns"
[[set.sun]]
toward = [0.0, 0.0, 1.0]
colour = [1.0, 0.8, 0.6]
[[set]]
name = "sky-high"
kind = "sky-high"
colour = [0.5, 0.5, 0.5]
[[set]]
name = "sky-low"
kind = "sky-low"
colour = [0.5, 0.5, 0.5]
[[set]]
name = "lamps"
kind = "lamps"
"#;

/// The first sun of `DAY`, `degrees` over the horizon.
fn sun_at(degrees: f32) -> Suns {
    let way = Quat::from_rotation_z(degrees.to_radians()) * Vec3::X;
    let colour = Vec3::new(1.0, 0.8, 0.6).powf(GAMMA);
    Suns {
        first: Some(Sun { way, colour }),
        second: None,
        curve: Some(Vec3::ONE),
    }
}

fn of(shares: &[Share], set: usize) -> Option<Share> {
    shares.iter().find(|share| share.set == set).copied()
}

#[test]
fn a_broken_index_of_sets_is_refused() {
    assert_eq!(Index::parse(DAY).unwrap().sets.len(), 6);
    for (from, to) in [
        ("kind = \"lamps\"", "kind = \"moss\""),
        ("name = \"lamps\"", "name = \"../lamps\""),
        ("toward = [0.0, 0.0, 1.0]", "toward = [0.0, 0.0, 0.0]"),
        ("kind = \"lamps\"", "kind = \"sky-high\""),
    ] {
        assert!(DAY.contains(from));
        assert!(Index::parse(&DAY.replacen(from, to, 1)).is_err(), "{to}");
    }
    assert!(Index::parse("").is_err());
}

#[test]
fn a_sun_between_two_baked_places_takes_a_share_of_both() {
    let day = Index::parse(DAY).unwrap();
    let mut light = day.made_for();
    let shares = day.shares(&light);
    assert_eq!(shares.len(), 4);
    assert!(shares.iter().all(|s| s.light.abs_diff_eq(Vec3::ONE, 1e-4)));
    assert_eq!(of(&shares, 0).unwrap().sunlit, 1.0);

    let mut before = shares;
    for degrees in (0..=90).step_by(1) {
        light.suns = sun_at(degrees as f32);
        let shares = day.shares(&light);
        let sunlit: f32 = shares.iter().map(|share| share.sunlit).sum();
        assert!((sunlit - 1.0).abs() < 1e-4, "at {degrees} degrees");
        // The light never jumps while the sun moves.
        for set in 0..3 {
            let sunlit = |s: &[Share]| of(s, set).map_or(0.0, |share| share.sunlit);
            assert!(
                (sunlit(&shares) - sunlit(&before)).abs() < 0.05,
                "at {degrees} degrees"
            );
        }
        before = shares;
    }
    light.suns = sun_at(22.5);
    let half = day.shares(&light);
    assert!((of(&half, 0).unwrap().sunlit - 0.5).abs() < 1e-3);
    assert!((of(&half, 1).unwrap().sunlit - 0.5).abs() < 1e-3);
    assert!(of(&half, 2).is_none());
    assert!(!still_shows(&half, &day.shares(&day.made_for())));

    light.suns = Suns::default();
    assert!(day.shares(&light).iter().all(|share| share.sunlit == 0.0));
}

#[test]
fn the_owner_s_clouds_sky_and_lamps_change_their_own_sets() {
    let scene = SceneSky {
        parts: Some(Arc::new(Index::parse(DAY).unwrap())),
        ..SceneSky::default()
    };
    let day = scene.parts.clone().unwrap();
    let mut now = SkyNow::of(&scene);
    let made = now.baked_light().unwrap();
    now.set_clouds(Clouds {
        bounced: 0.25,
        sky_high: Vec3::splat(0.5),
        sky_low: Vec3::new(1.0, 1.0, 2.0),
    });
    let shares = day.shares(&now.baked_light().unwrap());
    let light = |set| of(&shares, set).unwrap().light;
    assert!(light(0).abs_diff_eq(Vec3::splat(0.25), 1e-4));
    assert!(light(3).abs_diff_eq(Vec3::splat(0.5), 1e-4));
    assert!(light(4).abs_diff_eq(Vec3::new(1.0, 1.0, 2.0), 1e-4));
    assert_eq!(light(5), Vec3::ONE);
    // Clouds do not change where the suns reach.
    assert_eq!(of(&shares, 0).unwrap().sunlit, 1.0);

    now.set_clouds(Clouds::default());
    now.set_soft(made.sky_high, made.sky_low, 0.0);
    let shares = day.shares(&now.baked_light().unwrap());
    assert_eq!(of(&shares, 5).unwrap().light, Vec3::ZERO);

    // An area whose bake is not split has nothing to add up.
    let mut whole = SkyNow::of(&SceneSky::default());
    whole.set_soft(Vec3::ONE, Vec3::ONE, 1.0);
    assert!(whole.baked_light().is_none());
}

#[test]
fn the_sets_add_up_to_one_lightmap() {
    let share = |set, light, sunlit| Share { set, light, sunlit };
    let mut sum = Sum::default();
    let mut add = |share: Share, texel: [f32; 4], way: Vec3| {
        let light = Texels {
            width: 4,
            height: 4,
            at: |_| texel,
        };
        let ways = Texels {
            width: 2,
            height: 2,
            at: |_| [way.x, way.y, way.z, 1.0],
        };
        sum.add(&share, &light, Some(&ways))
    };
    add(
        share(0, Vec3::splat(0.75), 0.75),
        [4.0, 4.0, 4.0, 1.0],
        Vec3::X,
    )
    .unwrap();
    add(
        share(1, Vec3::splat(0.25), 0.25),
        [4.0, 4.0, 4.0, 0.0],
        Vec3::X,
    )
    .unwrap();
    add(
        share(5, Vec3::new(1.0, 0.0, 1.0), 0.0),
        [0.5, 9.0, 0.25, 1.0],
        Vec3::Y,
    )
    .unwrap();
    let small = Texels {
        width: 2,
        height: 2,
        at: |_| [0.0; 4],
    };
    assert!(
        sum.add(
            &share(2, Vec3::ONE, 0.0),
            &small,
            None::<&Texels<fn(usize) -> [f32; 4]>>
        )
        .is_err()
    );

    let (map, ways) = sum.finish().unwrap();
    assert_eq!((map.width, map.height, map.mips.len()), (4, 4, 3));
    assert_eq!(
        map.mips[0][..8],
        lightmap::pack_texel([4.5, 4.0, 4.25, 0.75])
    );
    let ways = ways.unwrap();
    let way = |at: usize| f32::from(ways.mips[0][at]) / 127.5 - 1.0;
    // The brighter light decides where most of it comes from.
    assert_eq!((ways.width, ways.height), (2, 2));
    assert!(way(0) > 0.9 && way(1).abs() < 0.2 && way(2).abs() < 0.05);
    assert!(Sum::default().finish().is_none());
}

#[test]
fn the_light_on_placeables_adds_up_as_linear_light() {
    let set = |light: f32| {
        let level = (level_of(Vec3::splat(light)) / GAIN).to_array();
        let lit = BakedPlaceable {
            meshes: vec![None, Some(vec![level; 3])],
            ..Default::default()
        };
        BTreeMap::from([(7u32, lit)])
    };
    let whole = |set| Share {
        set,
        light: Vec3::ONE,
        sunlit: 0.0,
    };
    let half = Share {
        light: Vec3::splat(0.5),
        ..whole(1)
    };
    let sum = add_placeables(vec![(whole(0), set(0.2)), (half, set(0.4))]);
    let meshes = &sum[&7].meshes;
    assert!(meshes[0].is_none());
    let light = linear_of(Vec3::from_array(meshes[1].as_ref().unwrap()[2]) * GAIN);
    assert!(light.abs_diff_eq(Vec3::splat(0.4), 1e-3), "{light}");
}
