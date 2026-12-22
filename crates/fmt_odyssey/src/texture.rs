//! TPC and TGA textures, decoded into layers of mip chains.
//!
//! TPC header (128 bytes): size of the first compressed image (0 when
//! uncompressed), a float kept as bits, width, height (u16), encoding, mip
//! count, then reserved bytes. Pixel data follows: each layer's mip chain in
//! turn. Text after the pixel data is the texture's TXI.
//!
//! Encodings: uncompressed 1 grey, 2 RGB, 4 RGBA (0x0c, swizzled BGRA, is an
//! Xbox layout and is refused); compressed 2 DXT1, 4 DXT5. kjk adds two
//! compressed encodings of its own, 5 for BC5 and 7 for BC7. The games never
//! read those files. They are read strictly (`check_modern`): a file that is
//! cut short, or whose pixels do not match the checksum in its header, is
//! refused. An image six
//! times as tall as wide is a cube map of six square faces. A TXI with
//! `proceduretype cycle` splits the image into `numx` × `numy` frames. Both
//! rules follow the xoreos reference, which reads these files more completely
//! than reone.
//!
//! TPC rows are stored bottom to top, like an uncompressed TGA without its
//! top-left flag, for DXT and raw data alike.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::txi::Txi;
use crate::{FormatError, dxt};

const TPC: &str = "TPC";
const TGA: &str = "TGA";
const TPC_HEADER: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Grey8,
    Rgb8,
    Rgba8,
    Dxt1,
    Dxt5,
    /// Two channels, red and green: a normal map or a hair flow map. The blue
    /// of a normal is worked out from them (`dxt::decode_bc5`).
    Bc5,
    /// Four channels in high quality.
    Bc7,
}

impl PixelFormat {
    /// Bytes of one 4x4 block, or `None` for a format without blocks.
    pub fn block_bytes(self) -> Option<usize> {
        match self {
            PixelFormat::Dxt1 => Some(8),
            PixelFormat::Dxt5 | PixelFormat::Bc5 | PixelFormat::Bc7 => Some(16),
            PixelFormat::Grey8 | PixelFormat::Rgb8 | PixelFormat::Rgba8 => None,
        }
    }

    /// Whether only kjk reads and writes TPCs of this format.
    pub fn is_modern(self) -> bool {
        matches!(self, PixelFormat::Bc5 | PixelFormat::Bc7)
    }

    /// Bytes for one mip level, with the block formats' minimum of one block.
    pub fn size(self, width: usize, height: usize) -> usize {
        let blocks = width.div_ceil(4) * height.div_ceil(4);
        match self {
            PixelFormat::Grey8 => width * height,
            PixelFormat::Rgb8 => width * height * 3,
            PixelFormat::Rgba8 => width * height * 4,
            PixelFormat::Dxt1 => blocks.max(1) * 8,
            PixelFormat::Dxt5 | PixelFormat::Bc5 | PixelFormat::Bc7 => blocks.max(1) * 16,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mip {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub format: PixelFormat,
    /// One entry per layer: six faces for a cube map, frames for a
    /// flip-book, else one. Each is a mip chain, largest first.
    pub layers: Vec<Vec<Mip>>,
    pub cube: bool,
    pub txi: Txi,
    /// Rows run bottom to top in the stored data.
    pub bottom_up: bool,
    /// Mip levels the header claims but the data does not hold.
    pub missing_mips: usize,
    /// A TPC's declared size of its first compressed image, when it differs
    /// from the size its dimensions give.
    pub declared_size: Option<(usize, usize)>,
    /// The file stores the texture's mip chain, as a TPC does. A TGA holds
    /// its first level alone, and the levels below it are made when it is
    /// loaded (`asset_odyssey::texture::TextureIr::from_texture`).
    pub mips_stored: bool,
    /// The float at bytes 4 to 8 of a TPC's header, which KOTOR's executable
    /// sorts its textures by, whatever the TXI's `alphamean` says. A TGA has
    /// none.
    pub header_key: Option<f32>,
}

/// The TXI a texture is drawn by, picked as KOTOR 2's executable picks it
/// (`CAuroraInterface::GetResource`). A loose TXI of the texture's name
/// comes first, even an empty one. Without one, the TXI stored in the TPC
/// of that name is used: `texture`'s own when it was read from a TPC, else
/// the TPC that `read` finds. A texture read from a TGA has no TXI of its
/// own, so a mod's TGA that replaces a stock TPC and ships no TXI keeps the
/// stock TPC's (High Quality Blasters' guns keep their env map). `read`
/// reads the resource of the texture's name and a type, the highest layer
/// first. `None` when there is no TXI anywhere.
pub fn texture_txi(
    texture: Option<&Texture>,
    read: impl Fn(crate::ResType) -> Option<Vec<u8>>,
) -> Option<Txi> {
    if let Some(bytes) = read(crate::ResType::TXI) {
        return Some(Txi::parse(&bytes));
    }
    if let Some(texture) = texture.filter(|texture| texture.mips_stored) {
        return Some(texture.txi.clone());
    }
    let tpc = read(crate::ResType::TPC)?;
    parse_tpc_txi(&tpc).ok()
}

struct TpcHeader {
    format: PixelFormat,
    width: usize,
    height: usize,
    cube: bool,
    layer_count: usize,
    mips: usize,
    first_size: usize,
    compressed: bool,
    pixel_bytes: u64,
    txi_offset: u64,
    header_key: f32,
}

fn parse_tpc_header(bytes: &[u8]) -> Result<TpcHeader, FormatError> {
    if bytes.len() < TPC_HEADER {
        return Err(FormatError::Truncated {
            format: TPC,
            needed: TPC_HEADER,
            len: bytes.len(),
        });
    }
    let u16_at = |at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
    let first_size = u32::from_le_bytes(bytes[0..4].try_into().expect("4 bytes")) as usize;
    let compressed = first_size != 0;
    let width = u16_at(8);
    let raw_height = u16_at(10);
    let encoding = bytes[12];
    let mips = usize::from(bytes[13]).max(1);
    let format = match (compressed, encoding) {
        (false, 1) => PixelFormat::Grey8,
        (false, 2) => PixelFormat::Rgb8,
        (false, 4) => PixelFormat::Rgba8,
        (true, 2) => PixelFormat::Dxt1,
        (true, 4) => PixelFormat::Dxt5,
        (true, 5) => PixelFormat::Bc5,
        (true, 7) => PixelFormat::Bc7,
        (false, 0x0c) => return Err(unsupported(TPC, "swizzled BGRA (Xbox) encoding".into())),
        (compressed, other) => {
            return Err(unsupported(
                TPC,
                format!("encoding {other} (compressed: {compressed})"),
            ));
        }
    };
    if width == 0 || raw_height == 0 {
        return Err(unsupported(TPC, format!("{width}x{raw_height} image")));
    }
    let cube = raw_height == width * 6;
    let layer_count = if cube { 6 } else { 1 };
    let height = if cube { width } else { raw_height };

    let mut chain_bytes = 0u64;
    for level in 0..mips {
        let (lw, lh) = ((width >> level).max(1), (height >> level).max(1));
        let size = if level == 0 && compressed {
            first_size as u64
        } else {
            format.size(lw, lh) as u64
        };
        chain_bytes = chain_bytes.saturating_add(size);
    }
    let pixel_bytes = chain_bytes.saturating_mul(layer_count as u64);
    let txi_offset = (TPC_HEADER as u64).saturating_add(pixel_bytes);
    let header_key = f32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if format.is_modern() {
        let whole = format.size(width, height);
        if first_size != whole {
            return Err(damaged(format!(
                "its header says its first level has {first_size} bytes, \
                 but {width}x{height} pixels of {format:?} have {whole}"
            )));
        }
        let most = (usize::BITS - width.max(height).leading_zeros()) as usize;
        if mips > most {
            return Err(damaged(format!(
                "its header says it has {mips} levels, \
                 but a {width}x{height} image has at most {most}"
            )));
        }
    }

    Ok(TpcHeader {
        format,
        width,
        height,
        cube,
        layer_count,
        mips,
        first_size,
        compressed,
        pixel_bytes,
        txi_offset,
        header_key,
    })
}

/// Where a BC5 or BC7 TPC's header holds the checksum of its pixels: 8 bytes
/// that the games' own TPCs leave at 0. A 0 there means that the file has none.
pub(crate) const CHECKSUM_AT: std::ops::Range<usize> = 16..24;

/// The checksum of a BC5 or BC7 TPC's pixel data. It is never 0. It reads 32
/// bytes at a time in four lanes, so a 4096 by 4096 texture takes a few
/// milliseconds.
pub fn pixel_checksum(pixels: &[u8]) -> u64 {
    const PRIME: u64 = 0x9e37_79b1_85eb_ca87;
    let mut lanes = [1u64, 2, 3, 4];
    let (chunks, rest) = pixels.as_chunks::<32>();
    for chunk in chunks {
        for (lane, word) in lanes.iter_mut().zip(chunk.as_chunks::<8>().0) {
            *lane = (*lane ^ u64::from_le_bytes(*word))
                .wrapping_mul(PRIME)
                .rotate_left(29);
        }
    }
    let mut sum = pixels.len() as u64;
    for lane in lanes {
        sum = (sum ^ lane).wrapping_mul(PRIME).rotate_left(31);
    }
    for &byte in rest {
        sum = (sum ^ u64::from(byte)).wrapping_mul(PRIME).rotate_left(11);
    }
    sum.max(1)
}

/// Refuses a BC5 or BC7 TPC whose pixel data is cut short or is not what was
/// written.
fn check_modern(header: &TpcHeader, bytes: &[u8]) -> Result<(), FormatError> {
    if !header.format.is_modern() {
        return Ok(());
    }
    let needed = usize::try_from(header.txi_offset).unwrap_or(usize::MAX);
    let Some(pixels) = bytes.get(TPC_HEADER..needed) else {
        return Err(FormatError::Truncated {
            format: TPC,
            needed,
            len: bytes.len(),
        });
    };
    let stored = u64::from_le_bytes(bytes[CHECKSUM_AT].try_into().expect("8 bytes"));
    if stored != 0 && stored != pixel_checksum(pixels) {
        return Err(damaged(
            "its pixels do not match the checksum in its header".into(),
        ));
    }
    Ok(())
}

fn damaged(why: String) -> FormatError {
    unsupported(TPC, format!("damaged file: {why}"))
}

/// Parses only the trailing TXI metadata from an in-memory TPC byte slice
/// without copying or allocating pixel mip data.
pub fn parse_tpc_txi(bytes: &[u8]) -> Result<Txi, FormatError> {
    let header = parse_tpc_header(bytes)?;
    let txi_at = header.txi_offset.min(bytes.len() as u64) as usize;
    Ok(Txi::parse(&bytes[txi_at..]))
}

/// Reads only the 128-byte TPC header and the trailing TXI text from a seekable
/// byte range (`base_offset..base_offset + len`), skipping all pixel data.
/// Returns `Ok(None)` when the header is truncated or invalid.
pub fn read_tpc_txi_at<R: Read + Seek>(
    reader: &mut R,
    base_offset: u64,
    len: u64,
) -> io::Result<Option<Txi>> {
    if len < TPC_HEADER as u64 {
        return Ok(None);
    }
    reader.seek(SeekFrom::Start(base_offset))?;
    let mut header_bytes = [0u8; TPC_HEADER];
    reader.read_exact(&mut header_bytes)?;
    let Ok(header) = parse_tpc_header(&header_bytes) else {
        return Ok(None);
    };
    if header.txi_offset >= len {
        return Ok(Some(Txi::default()));
    }
    let txi_len = (len - header.txi_offset) as usize;
    reader.seek(SeekFrom::Start(base_offset + header.txi_offset))?;
    let mut buf = vec![0u8; txi_len];
    reader.read_exact(&mut buf)?;
    Ok(Some(Txi::parse(&buf)))
}

/// Reads only the 128-byte TPC header and trailing TXI text from a seekable
/// stream of length `len`, skipping all pixel data.
pub fn read_tpc_txi<R: Read + Seek>(reader: &mut R, len: u64) -> io::Result<Option<Txi>> {
    read_tpc_txi_at(reader, 0, len)
}

/// Whether raw file bytes of `restype` set `blending additive` in a loose
/// `.txi` or a `.tpc`'s trailing TXI header.
pub fn file_sets_additive_blending(restype: crate::ResType, bytes: &[u8]) -> bool {
    match restype {
        crate::ResType::TXI => Txi::parse(bytes).is_additive(),
        crate::ResType::TPC => parse_tpc_txi(bytes).is_ok_and(|txi| txi.is_additive()),
        _ => false,
    }
}

/// Whether the file at `path` sets `blending additive`, reading only the
/// 128-byte header and trailing TXI text for `.tpc` files.
pub fn path_sets_additive_blending(restype: crate::ResType, path: &Path) -> io::Result<bool> {
    match restype {
        crate::ResType::TXI => {
            let bytes = std::fs::read(path)?;
            Ok(Txi::parse(&bytes).is_additive())
        }
        crate::ResType::TPC => {
            let mut file = File::open(path)?;
            let len = file.metadata()?.len();
            Ok(read_tpc_txi(&mut file, len)?.is_some_and(|txi| txi.is_additive()))
        }
        _ => Ok(false),
    }
}

fn unsupported(format: &'static str, what: String) -> FormatError {
    FormatError::Unsupported { format, what }
}

impl Texture {
    pub fn width(&self) -> usize {
        self.layers[0][0].width
    }

    pub fn height(&self) -> usize {
        self.layers[0][0].height
    }

    /// Whether it has alpha to draw by: an RGBA, DXT5 or BC7 image (DXT1 is drawn
    /// as RGB) with some texel of its first level less than opaque. One
    /// saved with an alpha channel it leaves opaque throughout draws as one
    /// without, so it is drawn so.
    pub fn has_alpha(&self) -> bool {
        let mut first = self.layers.iter().filter_map(|chain| chain.first());
        match self.format {
            PixelFormat::Rgba8 => first.any(|mip| {
                mip.data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|texel| texel[3] < 255)
            }),
            PixelFormat::Dxt5 => first.any(|mip| dxt::dxt5_see_through(&mip.data)),
            PixelFormat::Bc7 => first.any(|mip| dxt::bc7_see_through(&mip.data)),
            _ => false,
        }
    }

    /// Whether every texel of its first level is completely transparent
    /// (alpha 0 everywhere): an invisible body or head texture that uses a
    /// zeroed alpha channel to hide the mesh.
    pub fn all_transparent(&self) -> bool {
        let mut first = self
            .layers
            .iter()
            .filter_map(|chain| chain.first())
            .peekable();
        if first.peek().is_none() {
            return false;
        }
        match self.format {
            PixelFormat::Rgba8 => first.all(|mip| {
                let pixels = mip.data.as_chunks::<4>().0;
                !pixels.is_empty() && pixels.iter().all(|texel| texel[3] == 0)
            }),
            PixelFormat::Dxt5 => first.all(|mip| dxt::dxt5_all_transparent(&mip.data)),
            PixelFormat::Bc7 => first.all(|mip| dxt::bc7_all_transparent(&mip.data)),
            _ => false,
        }
    }

    /// One mip level as RGBA8, rows from the top.
    pub fn rgba(&self, layer: usize, mip: usize) -> Option<Vec<u8>> {
        let rgba = self.stored_rgba(layer, mip)?;
        if !self.bottom_up {
            return Some(rgba);
        }
        let row = self.layers[layer][mip].width * 4;
        Some(rgba.chunks_exact(row).rev().flatten().copied().collect())
    }

    /// One mip level as RGBA8, rows in stored order.
    pub fn stored_rgba(&self, layer: usize, mip: usize) -> Option<Vec<u8>> {
        let level = self.layers.get(layer)?.get(mip)?;
        let (w, h) = (level.width, level.height);
        Some(match self.format {
            PixelFormat::Dxt1 => dxt::decode(&level.data, w, h, false)?,
            PixelFormat::Dxt5 => dxt::decode(&level.data, w, h, true)?,
            PixelFormat::Bc5 => dxt::decode_bc5(&level.data, w, h)?,
            PixelFormat::Bc7 => dxt::decode_bc7(&level.data, w, h)?,
            PixelFormat::Rgba8 => level.data.get(..w * h * 4)?.to_vec(),
            PixelFormat::Rgb8 => level
                .data
                .get(..w * h * 3)?
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            PixelFormat::Grey8 => level
                .data
                .get(..w * h)?
                .iter()
                .flat_map(|&g| [g, g, g, 255])
                .collect(),
        })
    }

    /// A TPC; one whose TXI's flip-book frames do not fit its data (a mod's
    /// TXI written for another image) is read as the one image it holds.
    pub fn parse_tpc(bytes: &[u8]) -> Result<Texture, FormatError> {
        Texture::parse_tpc_with_txi(bytes, None)
    }

    /// A TPC, with the loose `.txi` beside it if there is one. A flip-book
    /// is read in the games' own layout first, each frame after the other
    /// with its own mip chain. A TPC that holds its frames as one sheet
    /// instead (`tpc_sheet`) is read as a grid, and one whose frames fit
    /// neither layout is read as the one image it holds. The texture's
    /// `txi` stays the one stored in the TPC: the loose one only lays out
    /// the frames, and `texture_txi` picks the TXI it is drawn by.
    pub fn parse_tpc_with_txi(
        bytes: &[u8],
        loose_txi: Option<&[u8]>,
    ) -> Result<Texture, FormatError> {
        let loose = loose_txi.map(Txi::parse);
        check_modern(&parse_tpc_header(bytes)?, bytes)?;
        Texture::tpc(bytes, true, loose.as_ref())
            .or_else(|_| Texture::tpc_sheet(bytes, loose.as_ref()))
            .or_else(|_| Texture::tpc(bytes, false, loose.as_ref()))
    }

    /// The grid of frames a TPC's flip-book holds, and whether the loose TXI
    /// named it. The TPC's own TXI names the frames when it has them. A
    /// loose TXI names them only for a TPC whose own TXI has none.
    fn tpc_frames(own: &Txi, loose: Option<&Txi>) -> Option<((u32, u32), bool)> {
        (own.cycle_frames().map(|frames| (frames, false)))
            .or_else(|| loose?.cycle_frames().map(|frames| (frames, true)))
    }

    fn tpc(bytes: &[u8], flip_book: bool, loose: Option<&Txi>) -> Result<Texture, FormatError> {
        let header = parse_tpc_header(bytes)?;
        let format = header.format;
        let mut width = header.width;
        let mut height = header.height;
        let cube = header.cube;
        let mut layer_count = header.layer_count;
        let mips = header.mips;
        let first_size = header.first_size;
        let compressed = header.compressed;
        let pixel_bytes = usize::try_from(header.pixel_bytes).unwrap_or(usize::MAX);
        let txi_at = header.txi_offset.min(bytes.len() as u64) as usize;
        let txi = Txi::parse(&bytes[txi_at..]);

        let mut first = compressed.then_some(first_size);
        // A flip-book stores each frame as its own full mip chain, and the
        // declared size covers all of them (measured on the games' files;
        // the header's mip count does not describe the frames). Every
        // flip-book TPC both games ship is compressed, counts one mip level
        // in its header, and declares more than one full image's bytes.
        let mut frame_budget = None;
        if let Some(((x, y), named_loose)) = Texture::tpc_frames(&txi, loose).filter(|_| flip_book)
        {
            let (x, y) = (x as usize, y as usize);
            if x > width || y > height {
                return Err(unsupported(
                    TPC,
                    format!("flip-book of {x}x{y} frames in a {width}x{height} image"),
                ));
            }
            // The bytes of a sheet and of the games' layout can come out the
            // same, so a flip-book is read in the games' layout unless the
            // file shows it is a sheet. A loose TXI that names frames the
            // TPC's own TXI lacks shows it: such a TPC was made from a sheet
            // and its TXI was left beside it. A compressed TPC whose first
            // image is one full image and whose header counts more mip
            // levels holds the sheet's own mip chain, which no flip-book of
            // the games' layout has.
            let sheet = named_loose
                || (compressed
                    && mips > 1
                    && first_size == format.size(width, height)
                    && bytes.len() >= TPC_HEADER + pixel_bytes);
            if sheet && width.is_multiple_of(x) && height.is_multiple_of(y) {
                return Err(unsupported(TPC, "flip-book stored as one sheet".into()));
            }
            layer_count = x * y;
            width /= x;
            height /= y;
            frame_budget = first.map(|total| total / layer_count);
            first = None;
        }

        let mut at = TPC_HEADER;
        let end = txi_at.max(TPC_HEADER + first_size.min(bytes.len() - TPC_HEADER));
        // Every layer holds at least one byte.
        let mut layers = Vec::with_capacity(layer_count.min(bytes.len()));
        let mut missing_mips = 0;
        for _ in 0..layer_count {
            let mut chain = Vec::with_capacity(mips);
            let frame_end = frame_budget.map(|budget| at + budget);
            let levels = if frame_budget.is_some() {
                usize::BITS as usize
            } else {
                mips
            };
            for level in 0..levels {
                let (w, h) = ((width >> level).max(1), (height >> level).max(1));
                let size = match (level, first) {
                    (0, Some(size)) => size.max(format.size(w, h)),
                    _ => format.size(w, h),
                };
                let limit = frame_end.unwrap_or(end).min(bytes.len());
                if at + size > limit {
                    if frame_budget.is_none() {
                        missing_mips += mips - level;
                    }
                    break;
                }
                chain.push(Mip {
                    width: w,
                    height: h,
                    data: bytes[at..at + size].to_vec(),
                });
                at += size;
                if (w, h) == (1, 1) {
                    break;
                }
            }
            if chain.is_empty() {
                return Err(FormatError::Truncated {
                    format: TPC,
                    needed: at + format.size(width, height),
                    len: bytes.len(),
                });
            }
            if let Some(frame_end) = frame_end
                && at != frame_end
            {
                return Err(unsupported(
                    TPC,
                    format!("flip-book frame ends at {at}, its share ends at {frame_end}"),
                ));
            }
            layers.push(chain);
        }
        let computed = format.size(width, height);
        let declared_size = first
            .filter(|&size| size != computed)
            .map(|size| (size, computed));
        Ok(Texture {
            format,
            layers,
            cube,
            txi,
            // Measured: font glyphs come out upside down when read top-down.
            bottom_up: true,
            missing_mips,
            declared_size,
            mips_stored: true,
            header_key: Some(header.header_key),
        })
    }

    /// Reads a TPC that holds its flip-book's frames as one sheet (a mod's)
    /// and cuts the sheet into the `columns` x `rows` frames that
    /// `tpc_frames` names, left to right from the band stored first.
    fn tpc_sheet(bytes: &[u8], loose: Option<&Txi>) -> Result<Texture, FormatError> {
        let mut sheet = Texture::tpc(bytes, false, loose)?;
        if sheet.cube {
            return Err(unsupported(TPC, "cube flip-book sheet".into()));
        }
        let Some(((cols, rows), _)) = Texture::tpc_frames(&sheet.txi, loose) else {
            return Err(unsupported(TPC, "not a flip-book sheet".into()));
        };
        let (cols, rows) = (cols as usize, rows as usize);
        let (width, height) = (sheet.width(), sheet.height());
        if cols == 0 || rows == 0 || !width.is_multiple_of(cols) || !height.is_multiple_of(rows) {
            return Err(unsupported(
                TPC,
                format!("flip-book of {cols}x{rows} frames in a {width}x{height} image"),
            ));
        }
        let (fw0, fh0) = (width / cols, height / rows);
        let mut format = sheet.format;
        let source_chain = std::mem::take(&mut sheet.layers)
            .into_iter()
            .next()
            .unwrap_or_else(Vec::new);
        let mut layers = vec![Vec::new(); cols * rows];
        match format {
            PixelFormat::Dxt1 | PixelFormat::Dxt5 | PixelFormat::Bc5 | PixelFormat::Bc7
                if !fw0.is_multiple_of(4) || !fh0.is_multiple_of(4) =>
            {
                let top = source_chain
                    .first()
                    .ok_or_else(|| unsupported(TPC, "empty TPC".into()))?;
                let decoded = match format {
                    PixelFormat::Bc5 => dxt::decode_bc5(&top.data, top.width, top.height),
                    PixelFormat::Bc7 => dxt::decode_bc7(&top.data, top.width, top.height),
                    _ => dxt::decode(
                        &top.data,
                        top.width,
                        top.height,
                        format == PixelFormat::Dxt5,
                    ),
                };
                let mut rgba =
                    decoded.ok_or_else(|| unsupported(TPC, "bad DXT sheet data".into()))?;
                if format == PixelFormat::Dxt1 {
                    for px in rgba.as_chunks_mut::<4>().0 {
                        px[3] = 255;
                    }
                }
                format = PixelFormat::Rgba8;
                slice_pixel_mip(&rgba, (top.width, top.height), (cols, rows), 4, &mut layers);
            }
            PixelFormat::Dxt1 | PixelFormat::Dxt5 | PixelFormat::Bc5 | PixelFormat::Bc7 => {
                let block_bytes = format.block_bytes().unwrap_or(16);
                for mip in &source_chain {
                    if !mip.width.is_multiple_of(cols) || !mip.height.is_multiple_of(rows) {
                        break;
                    }
                    let (fw, fh) = (mip.width / cols, mip.height / rows);
                    if !fw.is_multiple_of(4) || !fh.is_multiple_of(4) {
                        break;
                    }
                    let (bw, fbw, fbh) = (mip.width / 4, fw / 4, fh / 4);
                    for (index, chain) in layers.iter_mut().enumerate() {
                        let (col, band) = (index % cols, index / cols);
                        let row_start = band * fbh;
                        let mut data = Vec::with_capacity(fbw * fbh * block_bytes);
                        for by in row_start..row_start + fbh {
                            let start = (by * bw + col * fbw) * block_bytes;
                            data.extend_from_slice(&mip.data[start..start + fbw * block_bytes]);
                        }
                        chain.push(Mip {
                            width: fw,
                            height: fh,
                            data,
                        });
                    }
                }
            }
            PixelFormat::Grey8 | PixelFormat::Rgb8 | PixelFormat::Rgba8 => {
                let bpp = format.size(1, 1);
                for mip in &source_chain {
                    if !mip.width.is_multiple_of(cols) || !mip.height.is_multiple_of(rows) {
                        break;
                    }
                    slice_pixel_mip(
                        &mip.data,
                        (mip.width, mip.height),
                        (cols, rows),
                        bpp,
                        &mut layers,
                    );
                }
            }
        }
        if layers.first().is_none_or(Vec::is_empty) {
            return Err(unsupported(TPC, "unsliceable flip-book sheet".into()));
        }
        sheet.format = format;
        sheet.layers = layers;
        Ok(sheet)
    }

    pub fn parse_tga(bytes: &[u8]) -> Result<Texture, FormatError> {
        Texture::parse_tga_layers(bytes, 1)
    }

    /// A TGA flip-book: the image is a sheet of `columns` × `rows` equal
    /// frames, which its TXI's `proceduretype cycle` asks for with `numx`
    /// and `numy`. A TPC flip-book stores each frame as its own image; a
    /// TGA keeps them side by side in one picture, and each frame becomes a
    /// layer here, as a TPC's frames are. The frames are numbered as TSL's
    /// executable cuts them from the file's stored pixels: left to right
    /// along each band of rows, the band stored first being frame 0. Each
    /// frame keeps its rows in stored order, as the whole image does. A
    /// sheet that does not divide into whole frames is refused.
    pub fn parse_tga_frames(
        bytes: &[u8],
        columns: usize,
        rows: usize,
    ) -> Result<Texture, FormatError> {
        let mut sheet = Texture::parse_tga(bytes)?;
        let (width, height) = (sheet.width(), sheet.height());
        if columns == 0
            || rows == 0
            || !width.is_multiple_of(columns)
            || !height.is_multiple_of(rows)
        {
            return Err(unsupported(
                TGA,
                format!("flip-book of {columns}x{rows} frames in a {width}x{height} image"),
            ));
        }
        let texel = sheet.format.size(1, 1);
        let image = &sheet.layers[0][0].data;
        let mut layers = vec![Vec::new(); columns * rows];
        slice_pixel_mip(image, (width, height), (columns, rows), texel, &mut layers);
        sheet.layers = layers;
        sheet.cube = false;
        Ok(sheet)
    }

    /// A TGA whose image stacks `layers` equal layers in its stored order (a
    /// cube map's six faces, which its TXI's `cube` asks for, as xoreos
    /// splits it). Every layout a TGA writer produces is read: true colour
    /// at 15, 16, 24 or 32 bits, grey at 8 or 16 (with alpha), colour-mapped
    /// with any palette depth, each raw or run-length encoded; a colour map
    /// on an image that does not use it is skipped.
    ///
    /// The texels stay in the order the file stores them, and the first
    /// stored row is the bottom row, as in a TPC. The descriptor's two
    /// corner bits (0x10 for right to left, 0x20 for top to bottom) are
    /// ignored. TSL's executable never reads them. Its TGA reader and its
    /// texture loader hand the stored texels to the renderer as they are,
    /// and nothing turns them over. A mod's TGA whose header says it starts at the top left
    /// therefore looks right in the game only when its rows are stored
    /// bottom first. xoreos turns such a file over, and kjk did too. A file
    /// like that showed upside down in kjk, such as the sky over the Telos
    /// Polar Plateau in issue 559.
    pub fn parse_tga_layers(bytes: &[u8], layers: usize) -> Result<Texture, FormatError> {
        let truncated = |needed: usize| FormatError::Truncated {
            format: TGA,
            needed,
            len: bytes.len(),
        };
        let header = bytes.get(..18).ok_or(truncated(18))?;
        let u16_at = |at: usize| usize::from(u16::from_le_bytes([header[at], header[at + 1]]));
        let (id_len, mapped, kind) = (usize::from(header[0]), header[1] != 0, header[2]);
        let (map_first, map_len, map_depth) = (u16_at(3), u16_at(5), header[7]);
        let (width, height, depth, descriptor) = (u16_at(12), u16_at(14), header[16], header[17]);
        let rle = kind & 8 != 0;
        let mut at = 18 + id_len;
        let map_bytes = map_len * usize::from(map_depth).div_ceil(8);
        let palette = if mapped {
            let palette = bytes
                .get(at..at + map_bytes)
                .ok_or(truncated(at + map_bytes))?;
            at += map_bytes;
            Some(palette)
        } else {
            None
        };
        let colour = |depth: u8| Colour::of_depth(depth, descriptor & 0x0f);
        let refuse = || unsupported(TGA, format!("type {kind} at {depth} bits"));
        let (layout, palette) = match (kind & !8, depth) {
            (1, 8) => {
                let entry = colour(map_depth).ok_or_else(refuse)?;
                let palette = palette.ok_or_else(refuse)?;
                (PixelLayout::Index(entry, map_first), palette)
            }
            (2 | 3, 8) => (PixelLayout::Grey, &[][..]),
            (3, 16) => (PixelLayout::GreyAlpha, &[][..]),
            (2, depth) => (
                PixelLayout::Colour(colour(depth).ok_or_else(refuse)?),
                &[][..],
            ),
            _ => return Err(refuse()),
        };
        if width == 0 || height == 0 || layers == 0 || !height.is_multiple_of(layers) {
            return Err(unsupported(
                TGA,
                format!("{width}x{height} image of {layers} layers"),
            ));
        }
        let pixel = usize::from(depth).div_ceil(8);
        let count = width * height;
        // A run packet of 2 bytes or more expands to at most 128 pixels.
        let room = bytes.len().saturating_sub(at) * if rle { 128 } else { 1 };
        let mut stored = Vec::with_capacity((count * pixel).min(room));
        if rle {
            while stored.len() < count * pixel {
                let head = *bytes.get(at).ok_or(truncated(at + 1))?;
                at += 1;
                let run = usize::from(head & 0x7f) + 1;
                let take = if head & 0x80 != 0 { pixel } else { run * pixel };
                let values = bytes.get(at..at + take).ok_or(truncated(at + take))?;
                if head & 0x80 != 0 {
                    for _ in 0..run {
                        stored.extend_from_slice(values);
                    }
                } else {
                    stored.extend_from_slice(values);
                }
                at += take;
            }
            stored.truncate(count * pixel);
        } else {
            let values = bytes
                .get(at..at + count * pixel)
                .ok_or(truncated(at + count * pixel))?;
            stored.extend_from_slice(values);
        }
        let format = layout.format();
        let out = format.size(1, 1);
        let mut data = Vec::with_capacity(count * out);
        for texel in stored.chunks_exact(pixel) {
            let rgba = layout.rgba(texel, palette).ok_or_else(|| {
                unsupported(TGA, format!("colour index past its {map_len} entries"))
            })?;
            data.extend_from_slice(&rgba[..out]);
        }
        let row = width * out;
        let layer_height = height / layers;
        let layers: Vec<Vec<Mip>> = data
            .chunks_exact(row * layer_height)
            .map(|layer| {
                vec![Mip {
                    width,
                    height: layer_height,
                    data: layer.to_vec(),
                }]
            })
            .collect();
        Ok(Texture {
            format,
            cube: layers.len() == 6,
            layers,
            txi: Txi::default(),
            bottom_up: true,
            missing_mips: 0,
            declared_size: None,
            mips_stored: false,
            header_key: None,
        })
    }
}

/// How a TGA stores a colour, in a texel or a palette entry.
#[derive(Clone, Copy)]
enum Colour {
    Bgra,
    Bgr,
    /// 16 bits, the top one alpha.
    Argb1555,
    /// 15 or 16 bits, no alpha.
    Rgb555,
}

impl Colour {
    fn of_depth(depth: u8, alpha_bits: u8) -> Option<Colour> {
        Some(match depth {
            32 => Colour::Bgra,
            24 => Colour::Bgr,
            16 if alpha_bits > 0 => Colour::Argb1555,
            15 | 16 => Colour::Rgb555,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Colour::Bgra => 4,
            Colour::Bgr => 3,
            Colour::Argb1555 | Colour::Rgb555 => 2,
        }
    }

    fn rgba(self, stored: &[u8]) -> [u8; 4] {
        let five = |bits: u16| {
            let value = (bits & 0x1f) as u8;
            (value << 3) | (value >> 2)
        };
        match self {
            Colour::Bgra => [stored[2], stored[1], stored[0], stored[3]],
            Colour::Bgr => [stored[2], stored[1], stored[0], 255],
            Colour::Argb1555 | Colour::Rgb555 => {
                let bits = u16::from_le_bytes([stored[0], stored[1]]);
                let opaque = matches!(self, Colour::Rgb555) || bits & 0x8000 != 0;
                let alpha = if opaque { 255 } else { 0 };
                [five(bits >> 10), five(bits >> 5), five(bits), alpha]
            }
        }
    }
}

/// How a TGA stores one texel.
#[derive(Clone, Copy)]
enum PixelLayout {
    Colour(Colour),
    Grey,
    GreyAlpha,
    /// A byte indexing a palette whose entries are stored so; the first
    /// entry's index.
    Index(Colour, usize),
}

impl PixelLayout {
    fn format(self) -> PixelFormat {
        match self {
            PixelLayout::Colour(Colour::Bgr | Colour::Rgb555)
            | PixelLayout::Index(Colour::Bgr | Colour::Rgb555, _) => PixelFormat::Rgb8,
            PixelLayout::Grey => PixelFormat::Grey8,
            _ => PixelFormat::Rgba8,
        }
    }

    /// The texel as RGBA (grey first for grey); `None` for an index outside
    /// the palette.
    fn rgba(self, texel: &[u8], palette: &[u8]) -> Option<[u8; 4]> {
        Some(match self {
            PixelLayout::Colour(colour) => colour.rgba(texel),
            PixelLayout::Grey => [texel[0], texel[0], texel[0], 255],
            PixelLayout::GreyAlpha => [texel[0], texel[0], texel[0], texel[1]],
            PixelLayout::Index(entry, first) => {
                let at = usize::from(texel[0]).checked_sub(first)? * entry.size();
                entry.rgba(palette.get(at..at + entry.size())?)
            }
        })
    }
}

/// Slices a single uncompressed pixel mip level of size `(width, height)` into
/// `columns * rows` row-major frames (`bpp` bytes per texel).
fn slice_pixel_mip(
    image: &[u8],
    (width, height): (usize, usize),
    (columns, rows): (usize, usize),
    bpp: usize,
    layers: &mut [Vec<Mip>],
) {
    let (frame_width, frame_height) = (width / columns, height / rows);
    for (index, chain) in layers.iter_mut().enumerate() {
        let (column, band) = (index % columns, index / columns);
        let first_row = band * frame_height;
        let data = (first_row..first_row + frame_height)
            .flat_map(|y| {
                let start = (y * width + column * frame_width) * bpp;
                image[start..start + frame_width * bpp].iter().copied()
            })
            .collect();
        chain.push(Mip {
            width: frame_width,
            height: frame_height,
            data,
        });
    }
}
