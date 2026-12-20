//! Low wash-down scree on the fitted soil lip. Use the same stones and
//! their fitted offsets as the source rule. Leave the originals in place.
use bevy::math::Vec3;
use kjk_game::floor_pieces::PlacedPiece;
use kjk_game::flora_rules::drift;
use std::collections::HashSet;

pub(super) fn place(pieces: &mut Vec<PlacedPiece>, rule: &str, sites: &[Vec3]) {
    let models: Vec<_> = pieces
        .iter()
        .filter(|p| p.rule == rule && p.radius_m > 0.08 && p.floor_up[2] > 0.91)
        .cloned()
        .collect();
    if models.is_empty() {
        return;
    }
    let mut used = HashSet::new();
    let start = pieces.len();
    for &p in sites {
        let xy = p.truncate();
        let pocket = drift(xy, 0.45, 2059);
        if pocket < 0.735 || !used.insert((p * 2.5).floor().as_ivec3().to_array()) {
            continue;
        }
        let size = drift(xy, 0.135, 9371);
        let radius = 0.082 + 0.16 * size * size;
        if pieces.iter().any(|other| {
            p.distance_squared(Vec3::from_array(other.floor))
                < (0.78 * (other.radius_m + radius)).powi(2)
        }) {
            continue;
        }
        let index = (drift(xy, 0.11, 819) * models.len() as f32) as usize;
        let mut pebble = models[index.min(models.len() - 1)].clone();
        let ratio = radius / pebble.radius_m;
        let offset = Vec3::from_array(pebble.at) - Vec3::from_array(pebble.floor);
        pebble.floor = p.to_array();
        pebble.at = (p + offset * ratio - Vec3::Z * (0.16 * radius)).to_array();
        pebble.scale *= ratio;
        pebble.radius_m = radius;
        pebble.bed_m *= ratio;
        pebble.bed_reach_m *= ratio;
        pieces.push(pebble);
    }
    eprintln!(
        "bake-floor: {} scree stones on the soil lip",
        pieces.len() - start
    );
}
