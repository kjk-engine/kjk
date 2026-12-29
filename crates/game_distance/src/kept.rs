//! The far land in the store, so that only the first load of an area works
//! it out. Its key is the hash of everything the land is made from: the
//! area's drawn rooms, its far view's file with the models and pictures that
//! file names, the wind, the first sun, and the code that shapes the land.

use bevy::math::{Vec3, Vec4};
use bevy::prelude::Image;
use bevy::render::render_resource::TextureFormat;
use kjk_game::distance_file::Distance;

use crate::{Work, land};

/// The store's kind for the lands. A change to what `encode` writes needs the
/// next number here. A change to the shaping gives another key by itself
/// (`code`).
const KIND: &str = "cache/far-land-v1";

/// The most bytes that the kept lands of all areas take.
const MOST_BYTES: u64 = 512 << 20;

/// What the store holds of a land.
pub struct Made {
    pub parts: Vec<crate::Part>,
    /// How far the outline strays at most, in pixels.
    pub strays_px: f32,
}

/// The land that `make` gives, from the store when it is there, and whether
/// it was.
pub fn get_or_make(
    key: Option<store::Key>,
    make: impl FnOnce() -> Result<Made, String>,
) -> Result<(Made, bool), String> {
    let (Some(store), Some(key)) = (store::Store::open(), key) else {
        return Ok((make()?, false));
    };
    if let Some(made) = store.get(KIND, &key).and_then(|bytes| decode(&bytes)) {
        return Ok((made, true));
    }
    let made = make()?;
    if let Some(bytes) = encode(&made)
        && store.put(KIND, &key, &bytes).is_ok()
    {
        let _ = store.cap(KIND, MOST_BYTES);
    }
    Ok((made, false))
}

/// A stamp of the code that shapes the land: a hash of its text without its
/// comments and blank space.
fn code() -> blake3::Hash {
    let texts = [
        include_str!("lib.rs"),
        include_str!("land.rs"),
        include_str!("country.rs"),
        include_str!("../../distance/src/area.rs"),
        include_str!("../../distance/src/ground.rs"),
    ];
    let mut code = blake3::Hasher::new();
    for line in texts.iter().flat_map(|text| text.lines()) {
        let line = line.split_once("//").map_or(line, |(code, _)| code).trim();
        if !line.is_empty() {
            code.update(line.as_bytes());
            code.update(b"\n");
        }
    }
    code.finalize()
}

/// The key of the land of `work`. `None` when a file that it names cannot be
/// read.
pub fn key(work: &Work, wind: Option<bevy::math::Vec2>) -> Option<store::Key> {
    let Distance {
        landmarks, built, ..
    } = &work.file;
    let named = (landmarks.iter().map(|mark| &mark.model)).chain(
        built
            .iter()
            .flat_map(|built| [&built.model, &built.picture, &built.light]),
    );
    let mut files = blake3::Hasher::new();
    for name in named {
        files.update(blake3::hash(&std::fs::read(work.folder.join(name)).ok()?).as_bytes());
    }
    let rest = format!("{:?}", (&work.file, work.entry, wind, work.sun));
    Some(store::Key::of(
        KIND,
        &[
            code().as_bytes(),
            rooms(work).as_bytes(),
            files.finalize().as_bytes(),
            rest.as_bytes(),
        ],
    ))
}

/// The hash of what `distance::area::rooms` reads of the rooms.
fn rooms(work: &Work) -> blake3::Hash {
    let mut all = blake3::Hasher::new();
    for room in &work.rooms {
        all.update(format!("{} {:?}", room.name, room.floor_error).as_bytes());
        for corner in room.floor.iter().flatten().flatten() {
            all.update(&corner.to_le_bytes());
        }
        let Some(placed) = room.model.map(|index| &work.models[index]) else {
            continue;
        };
        all.update(format!("{:?}", kjk_game::scene::placement(placed)).as_bytes());
        for node in &placed.ir.nodes {
            let place = (&node.name, node.parent, node.translation, node.rotation);
            all.update(format!("{place:?}").as_bytes());
        }
        for clip in &placed.ir.animations {
            all.update(format!("{} {}", clip.name, clip.length).as_bytes());
            for track in &clip.tracks {
                all.update(format!("{} {:?}", track.node, track.positions).as_bytes());
            }
        }
        let replaced = kjk_game::replacement::draw_meshes(&work.area_data, &placed.ir, true);
        let meshes = replaced.as_deref().unwrap_or(&placed.ir.meshes);
        let hashes = land::on_threads(meshes.len(), 8, |n| {
            let mesh = &meshes[n];
            let mut own = blake3::Hasher::new();
            let facts = (mesh.node, mesh.alpha, &mesh.texture, mesh.positions.len());
            own.update(format!("{facts:?}").as_bytes());
            let mut bytes: Vec<u8> = Vec::with_capacity(12 * mesh.positions.len());
            bytes.extend(
                mesh.positions
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_le_bytes()),
            );
            own.update(&bytes);
            bytes.clear();
            bytes.extend(mesh.indices.iter().flat_map(|i| i.to_le_bytes()));
            own.update(&bytes);
            Some(own.finalize())
        });
        for hash in hashes.into_iter().flatten() {
            all.update(hash.as_bytes());
        }
    }
    all.finalize()
}

const FORMATS: [TextureFormat; 3] = [
    TextureFormat::Rgba8Unorm,
    TextureFormat::Rgba16Float,
    TextureFormat::R16Float,
];

fn numbers(out: &mut Vec<u8>, all: impl IntoIterator<Item = f32>) {
    out.extend(all.into_iter().flat_map(f32::to_le_bytes));
}

fn count(out: &mut Vec<u8>, count: usize) {
    out.extend((count as u32).to_le_bytes());
}

/// The bytes of `made`, or `None` for a picture that `decode` would not make.
fn encode(made: &Made) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    numbers(&mut out, [made.strays_px]);
    count(&mut out, made.parts.len());
    for part in &made.parts {
        let polar = &part.polar;
        let rows = std::iter::once(&polar.middle).chain(&polar.bands);
        numbers(&mut out, rows.flat_map(Vec4::to_array));
        let pictures = part.pictures.iter().flatten().chain(&part.heights);
        out.push(u8::from(part.pictures.is_some()) + 2 * u8::from(part.heights.is_some()));
        for image in pictures {
            let about = &image.texture_descriptor;
            let format = FORMATS.iter().position(|known| *known == about.format)?;
            for number in [
                format as u32,
                about.size.width,
                about.size.height,
                about.mip_level_count,
            ] {
                count(&mut out, number as usize);
            }
            let data = image.data.as_ref()?;
            count(&mut out, data.len());
            out.extend_from_slice(data);
        }
        count(&mut out, part.pieces.len());
        for piece in &part.pieces {
            numbers(&mut out, [piece.haze.unwrap_or(f32::NAN)]);
            count(&mut out, piece.positions.len());
            count(&mut out, piece.uvs.len());
            count(&mut out, piece.indices.len());
            numbers(&mut out, piece.positions.iter().flat_map(Vec3::to_array));
            numbers(&mut out, piece.normals.iter().flat_map(Vec3::to_array));
            numbers(&mut out, piece.colours.iter().copied().flatten());
            numbers(&mut out, piece.uvs.iter().copied().flatten());
            out.extend(piece.indices.iter().flat_map(|i| i.to_le_bytes()));
        }
    }
    let mut packed = lz4_flex::compress_prepend_size(&out);
    let own = blake3::hash(&packed);
    packed.extend(own.as_bytes());
    Some(packed)
}

/// Takes the bytes of `encode` apart, from the front.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn count(&mut self) -> Option<usize> {
        let bytes = self.take(4)?.first_chunk()?;
        Some(u32::from_le_bytes(*bytes) as usize)
    }

    /// `count` rows of `N` numbers.
    fn rows<const N: usize>(&mut self, count: usize) -> Option<Vec<[f32; N]>> {
        let bytes = self.take(count.checked_mul(4 * N)?)?;
        let words = bytes.as_chunks::<4>().0;
        Some(
            (words.as_chunks::<N>().0.iter())
                .map(|row| row.map(f32::from_le_bytes))
                .collect(),
        )
    }

    fn image(&mut self, in_rings: bool) -> Option<Image> {
        let format = *FORMATS.get(self.count()?)?;
        let size = [self.count()? as u32, self.count()? as u32];
        let levels = self.count()? as u32;
        let length = self.count()?;
        let data = self.take(length)?.to_vec();
        Some(if in_rings {
            crate::ring_image(size, data, format)
        } else {
            crate::built_image(size, levels, data)
        })
    }
}

/// What `encode` wrote, or `None` when `bytes` are not whole.
fn decode(bytes: &[u8]) -> Option<Made> {
    let (packed, own) = bytes.split_last_chunk::<32>()?;
    if blake3::hash(packed).as_bytes() != own {
        return None;
    }
    let plain = lz4_flex::decompress_size_prepended(packed).ok()?;
    let mut bytes = Bytes(&plain);
    let [strays_px] = *bytes.rows::<1>(1)?.first()?;
    let mut parts = Vec::new();
    for _ in 0..bytes.count()? {
        let rows: Vec<Vec4> = (bytes.rows::<4>(5)?.into_iter())
            .map(Vec4::from_array)
            .collect();
        let polar = crate::Polar {
            middle: rows[0],
            bands: [rows[1], rows[2], rows[3], rows[4]],
        };
        let holds = *bytes.take(1)?.first()?;
        let in_rings = polar.middle.z > 0.0;
        let pictures = if holds & 1 != 0 {
            Some([bytes.image(in_rings)?, bytes.image(in_rings)?])
        } else {
            None
        };
        let heights = if holds & 2 != 0 {
            Some(bytes.image(true)?)
        } else {
            None
        };
        let mut pieces = Vec::new();
        for _ in 0..bytes.count()? {
            let [haze] = *bytes.rows::<1>(1)?.first()?;
            let (corners, uvs, indices) = (bytes.count()?, bytes.count()?, bytes.count()?);
            let places = |rows: Vec<[f32; 3]>| rows.into_iter().map(Vec3::from_array).collect();
            pieces.push(land::Piece {
                positions: places(bytes.rows(corners)?),
                normals: places(bytes.rows(corners)?),
                colours: bytes.rows(corners)?,
                uvs: bytes.rows(uvs)?,
                indices: (bytes
                    .take(indices.checked_mul(4)?)?
                    .as_chunks::<4>()
                    .0
                    .iter())
                .map(|index| u32::from_le_bytes(*index))
                .collect(),
                haze: (!haze.is_nan()).then_some(haze),
            });
        }
        parts.push(crate::Part {
            pieces,
            pictures,
            heights,
            polar,
        });
    }
    bytes.0.is_empty().then_some(Made { parts, strays_px })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made() -> Made {
        let piece = |haze, uvs| land::Piece {
            positions: vec![Vec3::X, Vec3::Y, Vec3::Z],
            normals: vec![Vec3::Z; 3],
            colours: vec![[0.1, 0.2, 0.3, 1.0]; 3],
            indices: vec![2, 1, 0],
            haze,
            uvs,
        };
        let picture = |format, bytes| crate::ring_image([4, 2], vec![7; bytes], format);
        let in_rings = crate::Part {
            pieces: vec![piece(None, Vec::new())],
            pictures: Some([
                picture(TextureFormat::Rgba8Unorm, 32),
                picture(TextureFormat::Rgba16Float, 64),
            ]),
            heights: Some(picture(TextureFormat::R16Float, 16)),
            polar: crate::Polar {
                middle: Vec4::new(1.0, 2.0, 2.0, 4.0),
                bands: [Vec4::ONE; 4],
            },
        };
        let built = crate::built_image([4, 4], 2, vec![9; 80]);
        let of_models = crate::Part {
            pieces: vec![piece(Some(0.5), vec![[0.0, 1.0]; 3])],
            pictures: Some([built.clone(), built]),
            heights: None,
            polar: crate::Polar::default(),
        };
        Made {
            parts: vec![in_rings, of_models],
            strays_px: 1.5,
        }
    }

    #[test]
    fn a_kept_land_is_the_land_that_was_made() {
        let made = made();
        let bytes = encode(&made).unwrap();
        let kept = decode(&bytes).unwrap();
        assert_eq!(encode(&kept).unwrap(), bytes);
        assert_eq!(kept.strays_px, 1.5);
        for (kept, made) in kept.parts.iter().zip(&made.parts) {
            assert_eq!(kept.polar, made.polar);
            assert_eq!(kept.pieces[0].positions, made.pieces[0].positions);
            assert_eq!(kept.pieces[0].indices, made.pieces[0].indices);
            assert_eq!(kept.pieces[0].haze, made.pieces[0].haze);
            let (Some(kept), Some(made)) = (&kept.pictures, &made.pictures) else {
                panic!("a part lost its pictures");
            };
            for (kept, made) in kept.iter().zip(made) {
                assert_eq!(kept.data, made.data);
                assert_eq!(kept.texture_descriptor, made.texture_descriptor);
                assert_eq!(kept.sampler, made.sampler);
            }
        }
    }

    #[test]
    fn a_damaged_file_is_not_read() {
        let mut bytes = encode(&made()).unwrap();
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        bytes[40] ^= 1;
        assert!(decode(&bytes).is_none());
    }
}
