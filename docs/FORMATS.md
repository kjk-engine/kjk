# Data formats (`fmt_odyssey`)

Pure parsers over `&[u8]`; no file I/O. Containers are in [`VFS.md`](VFS.md).

| format | module | writes back | checked on |
|---|---|---|---|
| GFF V3.2 (are, git, ifo, dlg, gui, ut*, …) | `gff`, `gff_write`, `gff_audit` | yes | every copy in K1 and TSL |
| 2DA V2.b | `twoda` | yes | every copy |
| TLK V3.0 | `tlk` | no | `dialog.tlk` of both games |
| SSF V1.1 | `ssf` | yes | every copy |
| TPC, TGA, TXI | `texture`, `txi`, `dxt` | no | every copy; PNG export |
| MDL/MDX | `mdl` (reader), `asset_odyssey::model` (IR) | no | every copy parsed and converted |
| LYT, VIS | `lyt`, `vis` | yes, the same reading in the games' layout | every copy |
| WOK, PWK, DWK (walkmeshes) | `bwm` | yes | every copy |
| ERF, MOD, SAV, HAK | `erf` | yes, the same resources (no localized strings or build date) | every archive |
| LIP | `lip` | no | every copy |

```bash
kjk formats k1                             # parse, write back, compare; exit 1 on failure or loss
kjk formats ja                             # parse and check Jedi Academy BSP levels and MD3 models
kjk show k1 m01aa.are --module end_m01aa   # GFF as a tree, strings looked up in dialog.tlk
kjk show k1 appearance.2da                 # 2DA as rows
kjk show k1 c_bantha.mdl                   # model: animations, node tree, sample vertices
kjk texture k1 lda_bark04                  # texture to PNG (tpc first, then tga)
```

## What "writes back" means

`formats` sorts every write-back into:

- **identical**: the same bytes;
- **other layout**: a different order, same tree (the file came from a
  different BioWare tool, e.g. dialogues with `SoundExists` appended last);
- **irregular**: the file holds something a tree cannot represent, counted
  by `gff_audit` (unreached bytes, repeated labels, shared records);
- **lossy**: reading our output back gives a different tree. Always a bug.

The GFF writer uses BioWare's write order, measured from the games' files:
depth first; children written immediately; a struct's field-index block
reserved at full size on its second field; labels by first use.

## Reading rules the references follow

- GFF: when a struct repeats a label, `get` returns the last one (xoreos).
  No stock file has a repeated label with different values.
- 2DA: tab or NUL separate names (xoreos); `****` and `""` both mean "no
  value"; column names match ignoring case (xoreos).
- TLK: text only when flag bit 0 is set (both references).
- Strings are bytes in the game's code page; nothing decodes them yet.
- TPC rows run bottom to top; textures upload in stored order with UVs as is.
- A TGA whose TXI makes it a flip-book (`proceduretype cycle` with `numx`
  and `numy`) is a sheet of its frames, side by side. Each frame is cut out
  as its own layer, as a TPC flip-book stores its frames, and the mesh's
  UVs address one frame. The frames are numbered as TSL's executable cuts
  them from the file's pixels as stored: left to right along each band of
  rows, the band stored first being frame 0. A TGA stored bottom row first
  (the usual) so starts at the bottom band of the picture as an image
  viewer shows it. The executable shows each frame for `1 / fps` seconds
  and then moves to the next, back to frame 0 after the last. Mods ship
  such sheets for glowing blade edges (IRobert's vibroweapons, Selven
  "Legends") and for animated screens (Dark Hope's HD Terminal Texture and
  RepTab HD, whose consoles and workbenches cycle 9 and 4 frames).

## Malformed files

A broken or modded file is an error, never an abort, hang or panic:

- counts read from a file reserve at most what the file has room for;
- MDL node and AABB trees may read their headers at most four times the
  file's size, and GFF structs and fields at most four times their record
  count, so a file whose lists name a shared child twice per level fails
  instead of expanding exponentially (a tree reads each record once);
- a TXI flip-book needs `numx` and `numy` within the image's width and
  height, so a texture always has at least one layer; a TGA sheet that does
  not divide into whole frames is read as the one image it is;
- an MDL mesh whose faces name a vertex it lacks is refused
  (`Refusal::FaceOutsideVertices`); the rest of the model is drawn;
- an MDL node whose flag word is none of the twelve the games know is
  read as a plain node with no children, no controllers and no mesh
  (QUIRKS Q-0565); the rest of the model is read;
- in `fmt_ja`, a GLA needs at least one frame and every bone's parent chain
  must end at a root, and `{ … }` blocks nest at most 64 deep.

## Baked lighting containers (`asset_odyssey::lightmap`)

All multi-byte integers and floats are little-endian. Both decoders treat
buffers as untrusted and reject oversized dimensions, non-finite floats,
unknown flags, or truncated/trailing bytes without panicking.

### `.klm` linear HDR lightmaps (`KJK2` / legacy `KJK1`)

Each texel is 8 bytes of `Rgba16Float` (four IEEE 754 `binary16` channels:
linear HDR `R, G, B` and sunlit visibility `A` in `[0, 1]`). Maximum declared
width or height is `4096` (`KLM_MAX_SIDE`).

- **`KJK2` (current):** 16-byte header (`"KJK2"`, `width: u32`, `height: u32`,
  `flags: u32` = `0`) followed by a raw deflate stream of mip 0 (`width * height * 8`
  bytes), stored as 8 byte-shuffled horizontal-delta planes after 2-bit FP16
  mantissa rounding. Mips `1..N` are box-filtered on load (`halve_rgba16f`).
- **`KJK1` (legacy):** 16-byte header (`"KJK1"`, `width: u32`, `height: u32`,
  `mip_count: u32` in `1..=ilog2(max(w, h)) + 1`), followed by `mip_count`
  chunks of `(comp_len: u32, lz4_block[comp_len])`.

### `probes-hybrid.bin` indirect 3D probes (`KJP1`)

8-byte header (`"KJP1"`, `format: u32`) followed by a raw deflate stream
(capped at 128 MiB inflated) containing:

1. `sun_flags: u8` (only bits `0` and `1` allowed); if bit 0 is set, `sun1`
   (`way: [f32; 3]`, `colour: [f32; 3]`); if bit 1 is set, `sun2`
   (`way: [f32; 3]`, `colour: [f32; 3]`).
2. `room_count: u16`, then `room_count` UTF-8 strings (`len: u8`, `bytes[len]`).
3. `map_count: u16`, then `map_count` entries (`len: u8`, `name[len]`,
   `width: u16`, `height: u16`).
4. `probe_count: u32`, then `probe_count` fixed **62-byte** records:
   - `room_idx: u16` (2)
   - `at: [f32; 3]` (12)
   - `direct_scale: f16`, `sun1_vis: f16`, `sun2_vis: f16` (6)
   - `indirect: [[f16; 3]; 6]` (36)
   - `map_idx: u16` (`u16::MAX` = none) + `texel: u32` (6)

No trailing bytes are permitted after the final probe record.
