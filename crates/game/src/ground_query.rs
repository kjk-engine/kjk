//! The ground query: what the ground is at a point, for the systems that
//! must know what a character stands on. The prints (`footprints`), the step
//! sounds (`ambience`) and the landing dust (`landing_fx`) ask it first.
//!
//! It reads the mask the loader built (`ground::GroundMask`), the stamps
//! file's static wet map and the floor shape bake's pools, all on the
//! processor, so it gives the same answer on every graphics setting.
//!
//! It answers nothing, and the caller uses the walkmesh's `collision::Ground`
//! as before, when the run is under Classic lighting, when the area has no
//! ground file, when the point lies outside the mask or on a face nobody
//! walks on, or when no layer has any weight there (a metal deck in a sand
//! area). The mask is built under
//! Classic lighting too, so the query checks the lighting itself.

use bevy::math::Vec2;

use crate::ground::AreaGround;

/// The ground at a point.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundAt {
    /// The strongest layer there, and its share of the layers' weights.
    pub layer: usize,
    pub share: f32,
    /// The second strongest layer and its share, when another has weight.
    pub second: Option<(usize, f32)>,
    /// The strongest layer's floor material (`surface_ground`), if it
    /// names one.
    pub material: Option<String>,
    /// The sound of a step there and the particles a landing throws, from
    /// the strongest layer, when it or its material names them.
    pub sound: Option<collision::Ground>,
    pub dust: Option<collision::Ground>,
    /// How deep a boot presses, from 0 to 1: the layers' softness weighed
    /// by their weights. The stamps file's `[footprints]` softness wins over
    /// a layer's own.
    pub soft: f32,
    /// The print look of the strongest layer (`ground::Ground::prints`).
    pub print: usize,
    /// How wet the ground is, from 0 to 1: the stamps file's static wet
    /// rule, or 1 under a pool.
    pub wet: f32,
    /// The depth of the pool water over the point, in metres.
    pub pool_m: f32,
}

/// The ground of `g` at `at` (game X and Y, in metres), with `pool_m` metres
/// of the floor bake's pool water over it. None under Classic lighting,
/// outside the mask, or where no layer has weight.
pub fn ground_at(g: &AreaGround, at: Vec2, pool_m: f32) -> Option<GroundAt> {
    if crate::light_mode::classic() {
        return None;
    }
    ground_at_any_lighting(g, at, pool_m)
}

/// `ground_at` without the Classic check, for tests and tools.
#[doc(hidden)]
pub fn ground_at_any_lighting(g: &AreaGround, at: Vec2, pool_m: f32) -> Option<GroundAt> {
    let m = &g.mask;
    let c = ((at - m.min) / m.cell).floor().as_ivec2();
    if c.x < 0 || c.y < 0 || c.x as usize >= m.width || c.y as usize >= m.height {
        return None;
    }
    let i = c.y as usize * m.width + c.x as usize;
    // Faces nobody walks on (`GroundMask::walkable`) make no prints and no
    // steps.
    if !m.walkable.get(i).copied().unwrap_or(false) {
        return None;
    }
    let weights = m.data.get(i * 4..i * 4 + 4)?;
    let total = weights.iter().map(|&v| v as f32).sum::<f32>();
    if total <= 0.0 {
        return None;
    }
    let layers = &g.ground.layers;
    let mut order: Vec<(usize, u8)> = (0..layers.len().min(4)).map(|l| (l, weights[l])).collect();
    // The strongest first; between equal weights, the first layer.
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let (strongest, top) = order[0];
    let second = order
        .get(1)
        .filter(|(_, w)| *w > 0)
        .map(|&(l, w)| (l, w as f32 / total));
    let boots = g.stamps.as_ref().and_then(|s| s.boots.as_ref());
    let soft = layers
        .iter()
        .zip(weights)
        .map(|(l, &w)| {
            let own = boots.and_then(|(rule, _, _)| rule.soft.get(&l.name).copied());
            w as f32 * own.or(l.soft).unwrap_or(0.)
        })
        .sum::<f32>()
        / total.max(1.);
    // The boots' wet map lies on the walkmesh's own grid (`walk_grid`).
    let [ox, oy, walk_width, walk_height] = m.walk_grid;
    let (wx, wy) = (c.x as usize, c.y as usize);
    let in_walk = wx >= ox && wy >= oy && wx - ox < walk_width && wy - oy < walk_height;
    let wet = if pool_m > 0. {
        1.
    } else {
        boots
            .filter(|_| in_walk)
            .and_then(|(_, wet, _)| wet.get((wy - oy) * walk_width + wx - ox))
            .map_or(0., |&w| w as f32 / 255.)
    };
    let layer = &layers[strongest];
    Some(GroundAt {
        layer: strongest,
        share: top as f32 / total,
        second,
        material: layer.material.clone(),
        sound: layer.sound,
        dust: layer.dust,
        soft,
        print: layer.print,
        wet,
        pool_m,
    })
}
