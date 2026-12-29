//! The layers of an area's water kept in the store (`bake::Layers::bake`).
//! Their key is the hash of everything the bake reads: the triangles, the
//! floor's colours, the bodies and the numbers of the water files. A change
//! to any of them gives another key, and the layers are baked again.

use bevy::math::{Vec2, Vec3};
use kjk_game::water_field::SprayLine;

use super::bake::{Baked, FloorTexture, Grid, Layers, Tri};

/// The store's kind for one grid's layers. A change to what `Layers::bake`
/// gives for the same area needs the next number here.
const KIND: &str = "cache/water-layers-v3";

/// The most bytes that the kept layers of all areas take.
const MOST_BYTES: u64 = 512 << 20;

impl Layers<'_> {
    /// The layers of both grids. The second is `None` when it has to wait for
    /// the direction of the swell that the first one finds.
    pub(super) fn stored_both(
        &self,
        fine: &Grid,
        coarse: &Grid,
        swell_dir: Option<Vec2>,
    ) -> (Baked, Option<Baked>) {
        if swell_dir.is_none() {
            return (self.stored(fine, None), None);
        }
        std::thread::scope(|scope| {
            let coarse = scope.spawn(|| self.stored(coarse, swell_dir));
            let fine = self.stored(fine, swell_dir);
            let coarse = coarse
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            (fine, Some(coarse))
        })
    }

    /// `bake`'s layers of `grid`, from the store when they are there.
    pub(super) fn stored(&self, grid: &Grid, swell_dir: Option<Vec2>) -> Baked {
        let Some(store) = store::Store::open() else {
            return self.bake(grid, swell_dir);
        };
        let key = self.key(grid, swell_dir);
        if let Some(baked) = store.get(KIND, &key).and_then(|bytes| decode(&bytes)) {
            return baked;
        }
        let baked = self.bake(grid, swell_dir);
        if store.put(KIND, &key, &encode(&baked)).is_ok() {
            let _ = store.cap(KIND, MOST_BYTES);
        }
        baked
    }

    /// The hash of everything `bake` reads. Each field is named, so that a
    /// new one does not compile until it is added here.
    fn key(&self, grid: &Grid, swell_dir: Option<Vec2>) -> store::Key {
        let Layers {
            bodies,
            water,
            solids,
            rivers,
            stones,
            textures,
            texture_names,
            liquid_names,
            wet_zones,
            deep_m,
            shelf,
            swell_period,
            swell_m,
            break_ratio,
            paint,
            paint_range,
            corners,
        } = self;
        let Grid { min, cell, n } = grid;
        let mut triangles = blake3::Hasher::new();
        for tri in water.iter().map(|(tri, ..)| tri).chain(solids.iter()) {
            let Tri { v, uv, texture } = tri;
            let mut row = [0u8; 15 * 4 + 8];
            let numbers =
                (v.iter().flat_map(|v| v.to_array())).chain(uv.iter().flat_map(|v| v.to_array()));
            for (at, number) in numbers.enumerate() {
                row[at * 4..at * 4 + 4].copy_from_slice(&number.to_bits().to_le_bytes());
            }
            row[60..].copy_from_slice(&texture.map_or(u64::MAX, |t| t as u64).to_le_bytes());
            triangles.update(&row);
        }
        let mut colours = blake3::Hasher::new();
        for FloorTexture { side, rgb, green } in *textures {
            colours.update(format!("{side:?} {green:?} {}", rgb.len()).as_bytes());
            let bytes: Vec<u8> = (rgb.iter().flat_map(|c| c.to_array()))
                .flat_map(|number| number.to_bits().to_le_bytes())
                .collect();
            colours.update(&bytes);
        }
        let kinds: Vec<_> = (water.iter())
            .map(|(_, role, liquid, name, flow)| (role, liquid, name, flow))
            .collect();
        let rest = format!(
            "{:?}",
            (
                (
                    bodies,
                    kinds,
                    solids.len(),
                    texture_names,
                    liquid_names,
                    wet_zones
                ),
                (deep_m, shelf, swell_period, swell_m, break_ratio),
                (paint, paint_range, corners, rivers, stones),
                (min, cell, n, swell_dir),
            )
        );
        store::Key::of(
            KIND,
            &[
                triangles.finalize().as_bytes(),
                colours.finalize().as_bytes(),
                rest.as_bytes(),
            ],
        )
    }
}

fn encode((layers, dir, floor, offset, spray): &Baked) -> Vec<u8> {
    let mut numbers = vec![dir.x, dir.y, *offset, f32::from(u8::from(floor.is_some()))];
    numbers.extend(floor.unwrap_or(Vec3::ZERO).to_array());
    let mut out = Vec::new();
    for line in spray {
        numbers.extend(line.from.to_array());
        numbers.extend(line.to.to_array());
        numbers.extend(line.travel.to_array());
    }
    out.extend((spray.len() as u32).to_le_bytes());
    out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    out.extend(
        spray
            .iter()
            .flat_map(|line| (line.liquid as u32).to_le_bytes()),
    );
    out.extend(lz4_flex::compress_prepend_size(layers));
    let own = blake3::hash(&out);
    out.extend(own.as_bytes());
    out
}

/// What `encode` wrote, or `None` when `bytes` are not whole.
fn decode(bytes: &[u8]) -> Option<Baked> {
    let (rest, own) = bytes.split_last_chunk::<32>()?;
    if blake3::hash(rest).as_bytes() != own {
        return None;
    }
    let mut words = rest.as_chunks::<4>().0.iter().copied();
    let lines = u32::from_le_bytes(words.next()?) as usize;
    let mut number = || words.next().map(f32::from_le_bytes);
    let dir = Vec2::new(number()?, number()?);
    let offset = number()?;
    let has_floor = number()? == 1.0;
    let floor = Vec3::new(number()?, number()?, number()?);
    let mut spray = Vec::new();
    for _ in 0..lines {
        spray.push(SprayLine {
            from: Vec3::new(number()?, number()?, number()?),
            to: Vec3::new(number()?, number()?, number()?),
            travel: Vec2::new(number()?, number()?),
            liquid: 0,
        });
    }
    for line in &mut spray {
        line.liquid = u32::from_le_bytes(words.next()?) as usize;
    }
    let layers = lz4_flex::decompress_size_prepended(rest.get((8 + lines * 9) * 4..)?).ok()?;
    Some((layers, dir, has_floor.then_some(floor), offset, spray))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kjk_game::water_field::Body;
    use kjk_game::water_files::Role;

    fn floor(height: f32) -> Vec<Tri> {
        let corner = |x: f32, z: f32| Vec3::new(x, height + 0.1 * x, z);
        [
            [(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0)],
            [(-20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)],
        ]
        .into_iter()
        .map(|t| Tri {
            v: t.map(|(x, z)| corner(x, z)),
            uv: t.map(|(x, z)| Vec2::new(x, z) * 0.1),
            texture: Some(0),
        })
        .collect()
    }

    #[test]
    fn stored_layers_are_the_baked_ones_and_every_input_counts() {
        let bodies = [Body {
            role: Role::Sea,
            liquid: Some("sea".into()),
            height: 0.0,
            bounds: bevy::math::Vec4::new(-20.0, -20.0, 20.0, 20.0),
            textures: vec!["water".into()],
            flow: Vec3::ZERO,
        }];
        let sheet = floor(0.0).into_iter().map(|mut tri| {
            for v in &mut tri.v {
                v.y = 0.0;
            }
            tri.texture = None;
            (tri, Role::Sea, Some(0), "water".to_string(), None)
        });
        let water: Vec<_> = sheet.collect();
        let solids = floor(-0.5);
        let textures = [FloorTexture {
            side: (2, 1),
            rgb: vec![Vec3::splat(0.2), Vec3::splat(0.7)],
            green: (0.2, 0.7),
        }];
        let names = ["sand".to_string()];
        let liquids = ["sea".to_string()];
        let layers = || Layers {
            bodies: &bodies,
            water: &water,
            solids: &solids,
            rivers: &[],
            stones: &[],
            textures: &textures,
            texture_names: &names,
            liquid_names: &liquids,
            wet_zones: &[],
            deep_m: 2.0,
            shelf: 0.05,
            swell_period: 6.0,
            swell_m: 0.4,
            break_ratio: 0.8,
            paint: &[None],
            paint_range: (0.0, 1.0),
            corners: [
                Vec2::splat(-20.0),
                Vec2::splat(20.0),
                Vec2::splat(-20.0),
                Vec2::splat(20.0),
            ],
        };
        let grid = |cell: f32| Grid {
            min: Vec2::splat(-20.0),
            cell,
            n: 64,
        };
        let baked = layers().bake(&grid(0.6), None);
        assert!(!baked.4.is_empty(), "the test covers the spray lines");
        assert!(baked.2.is_some(), "the test covers the floor's colour");
        let kept = encode(&baked);
        assert_eq!(decode(&kept).unwrap(), baked);
        assert!(decode(&kept[1..]).is_none() && decode(&kept[..kept.len() - 4]).is_none());

        let key = layers().key(&grid(0.6), None);
        assert_eq!(layers().key(&grid(0.6), None), key);
        let other_floor = floor(-0.6);
        let other_colour = [FloorTexture {
            side: (2, 1),
            rgb: vec![Vec3::splat(0.2), Vec3::splat(0.6)],
            green: (0.2, 0.7),
        }];
        let others = [
            layers().key(&grid(0.7), None),
            layers().key(&grid(0.6), Some(Vec2::X)),
            Layers {
                solids: &other_floor,
                ..layers()
            }
            .key(&grid(0.6), None),
            Layers {
                textures: &other_colour,
                ..layers()
            }
            .key(&grid(0.6), None),
            Layers {
                water: &water[1..],
                ..layers()
            }
            .key(&grid(0.6), None),
            Layers {
                shelf: 0.06,
                ..layers()
            }
            .key(&grid(0.6), None),
            Layers {
                swell_m: 0.5,
                ..layers()
            }
            .key(&grid(0.6), None),
        ];
        for (at, other) in others.iter().enumerate() {
            assert_ne!(*other, key, "change {at}");
        }
    }
}
