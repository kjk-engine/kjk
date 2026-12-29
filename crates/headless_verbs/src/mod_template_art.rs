//! The pictures, the tune and the code module that `kjk mod new` puts into a
//! new mod. kjk makes them itself, so a new mod has nothing in it that belongs
//! to somebody else.

use std::f32::consts::TAU;
use std::io::Cursor;

use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

/// A colour with a red, a green and a blue part from 0 to 1.
type Colour = [f32; 3];

const STEEL: Colour = [0.62, 0.64, 0.68];
const RUBBER: Colour = [0.13, 0.13, 0.14];
const CLOTH: Colour = [0.24, 0.30, 0.42];
const PAINT: Colour = [0.20, 0.42, 0.62];
const CRATE: Colour = [0.55, 0.30, 0.12];

/// A number from 0 to 1 that looks random and is always the same for the same
/// place.
fn noise(x: u32, y: u32) -> f32 {
    let mut mixed = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2C1B_3C6D);
    mixed = (mixed ^ (mixed >> 12)).wrapping_mul(0x297A_2D39);
    (mixed ^ (mixed >> 15)) as f32 / u32::MAX as f32
}

/// `colour` with its brightness multiplied by `light`, as three bytes.
fn shade(colour: Colour, light: f32) -> [u8; 3] {
    colour.map(|part| (part * light * 255.0).clamp(0.0, 255.0) as u8)
}

fn png(encode: impl FnOnce(&mut Cursor<Vec<u8>>) -> image::ImageResult<()>) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    encode(&mut bytes).expect("a picture in memory is always written");
    bytes.into_inner()
}

/// A square picture of `colour`, whose brightness at each point is `light`.
fn surface(size: u32, colour: Colour, light: impl Fn(u32, u32) -> f32) -> Vec<u8> {
    let picture = RgbImage::from_fn(size, size, |x, y| Rgb(shade(colour, light(x, y))));
    png(|bytes| picture.write_to(bytes, ImageFormat::Png))
}

/// Brushed steel: fine lines along the picture's width.
pub fn metal() -> Vec<u8> {
    surface(256, STEEL, |x, y| {
        0.8 + 0.25 * noise(0, y) + 0.1 * noise(x / 16, y) - 0.1 * noise(x, y)
    })
}

/// Black rubber with ribs across it.
pub fn grip() -> Vec<u8> {
    surface(256, RUBBER, |x, y| {
        let rib = ((y as f32 / 32.0) * TAU).sin();
        1.0 + 0.7 * rib + 0.15 * noise(x, y)
    })
}

/// Woven cloth with soft folds.
pub fn cloth() -> Vec<u8> {
    surface(512, CLOTH, |x, y| {
        let thread = if (x / 2 + y / 2) % 2 == 0 { 1.06 } else { 0.94 };
        let fold = (x as f32 / 512.0 * TAU * 5.0 + (y as f32 / 90.0).sin()).sin();
        thread * (0.95 + 0.12 * fold + 0.08 * noise(x, y))
    })
}

/// Painted metal plates with dark seams, `plate` points wide.
fn plates(size: u32, plate: u32, colour: Colour) -> Vec<u8> {
    surface(size, colour, |x, y| {
        let edge = |at: u32| (at % plate).min(plate - 1 - at % plate);
        let seam = if edge(x).min(edge(y)) < 2 { 0.45 } else { 1.0 };
        let plate_light = 0.9 + 0.2 * noise(x / plate, y / plate);
        seam * plate_light * (0.95 + 0.1 * noise(x / 3, y / 3))
    })
}

/// Blue paint for a droid.
pub fn droid_paint() -> Vec<u8> {
    plates(512, 64, PAINT)
}

/// Orange paint for a footlocker.
pub fn crate_paint() -> Vec<u8> {
    plates(256, 64, CRATE)
}

/// One thick line of an icon. The radius changes from its start to its end.
struct Stroke {
    from: [f32; 2],
    to: [f32; 2],
    radius: [f32; 2],
    colour: Colour,
}

/// An icon of 64 by 64 points with a transparent background. A later stroke
/// lies over an earlier one.
fn icon(strokes: &[Stroke]) -> Vec<u8> {
    let picture = RgbaImage::from_fn(64, 64, |x, y| {
        let mut point = Rgba([0, 0, 0, 0]);
        for Stroke {
            from,
            to,
            radius,
            colour,
        } in strokes
        {
            let (along, across) = (
                [to[0] - from[0], to[1] - from[1]],
                [x as f32 + 0.5 - from[0], y as f32 + 0.5 - from[1]],
            );
            let length = along[0] * along[0] + along[1] * along[1];
            let at = ((across[0] * along[0] + across[1] * along[1]) / length).clamp(0.0, 1.0);
            let (dx, dy) = (across[0] - at * along[0], across[1] - at * along[1]);
            let wide = radius[0] + (radius[1] - radius[0]) * at;
            let cover = (wide - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                // The light falls from the top left.
                let light = 1.05 - 0.45 * (dx + dy) / wide.max(1.0);
                let [r, g, b] = shade(*colour, light);
                let alpha = (cover * 255.0) as u8;
                point = Rgba([r, g, b, alpha.max(point[3])]);
            }
        }
        point
    });
    png(|bytes| picture.write_to(bytes, ImageFormat::Png))
}

/// A stroke on the line from the top left to the bottom right, where the games
/// draw their weapons. The places go from 0 to 64.
fn diagonal(from: f32, to: f32, radius: [f32; 2], colour: Colour) -> Stroke {
    Stroke {
        from: [from, from],
        to: [to, to],
        radius,
        colour,
    }
}

pub fn sword_icon() -> Vec<u8> {
    icon(&[
        diagonal(5.0, 42.0, [0.6, 3.0], STEEL),
        Stroke {
            from: [38.0, 48.0],
            to: [48.0, 38.0],
            radius: [2.2, 2.2],
            colour: STEEL,
        },
        diagonal(45.0, 57.0, [2.4, 2.4], RUBBER),
        diagonal(58.0, 59.0, [3.4, 3.4], STEEL),
    ])
}

pub fn saber_icon() -> Vec<u8> {
    icon(&[
        diagonal(14.0, 50.0, [4.2, 4.2], RUBBER),
        diagonal(12.0, 20.0, [4.8, 5.2], STEEL),
        diagonal(27.0, 29.0, [5.0, 5.0], STEEL),
        diagonal(47.0, 52.0, [4.8, 5.2], STEEL),
    ])
}

pub fn double_saber_icon() -> Vec<u8> {
    icon(&[
        diagonal(8.0, 56.0, [3.4, 3.4], RUBBER),
        diagonal(6.0, 14.0, [4.2, 3.8], STEEL),
        diagonal(21.0, 23.0, [4.0, 4.0], STEEL),
        diagonal(41.0, 43.0, [4.0, 4.0], STEEL),
        diagonal(50.0, 58.0, [3.8, 4.2], STEEL),
    ])
}

/// A blaster whose barrel points to the left.
pub fn pistol_icon() -> Vec<u8> {
    let stroke = |from, to, radius: f32, colour| Stroke {
        from,
        to,
        radius: [radius; 2],
        colour,
    };
    icon(&[
        stroke([47.0, 30.0], [52.0, 48.0], 4.5, RUBBER),
        stroke([40.0, 34.0], [40.0, 38.0], 1.2, STEEL),
        stroke([36.0, 40.0], [48.0, 40.0], 1.2, STEEL),
        stroke([6.0, 25.0], [30.0, 25.0], 2.6, STEEL),
        stroke([6.0, 25.0], [9.0, 25.0], 3.4, RUBBER),
        stroke([28.0, 27.0], [52.0, 27.0], 6.0, STEEL),
        stroke([34.0, 17.0], [48.0, 17.0], 2.4, RUBBER),
    ])
}

pub fn robe_icon() -> Vec<u8> {
    let sleeve = |to: [f32; 2], from: [f32; 2]| Stroke {
        from,
        to,
        radius: [6.0, 8.0],
        colour: CLOTH.map(|part| part * 0.8),
    };
    icon(&[
        sleeve([12.0, 42.0], [24.0, 18.0]),
        sleeve([52.0, 42.0], [40.0, 18.0]),
        Stroke {
            from: [32.0, 18.0],
            to: [32.0, 46.0],
            radius: [10.0, 15.0],
            colour: CLOTH,
        },
        Stroke {
            from: [20.0, 33.0],
            to: [44.0, 33.0],
            radius: [2.0, 2.0],
            colour: CLOTH.map(|part| part * 0.5),
        },
    ])
}

/// A short, slow tune as a WAV file. It ends in silence, so that it can repeat.
pub fn tune() -> Vec<u8> {
    const RATE: u32 = 22_050;
    /// The seconds from one note to the next.
    const STEP: f32 = 0.6;
    // Half steps above the A below middle C.
    const NOTES: [i32; 16] = [0, 3, 7, 12, 10, 7, 3, 5, 0, 3, 8, 12, 10, 8, 7, 0];
    let length = STEP * (NOTES.len() + 3) as f32;
    let samples = (0..(length * RATE as f32) as u32).map(|n| {
        let now = n as f32 / RATE as f32;
        let mut sum = 0.0;
        for (at, note) in NOTES.iter().enumerate() {
            let since = now - at as f32 * STEP;
            if !(0.0..3.0 * STEP).contains(&since) {
                continue;
            }
            let pitch = 220.0 * 2f32.powf(*note as f32 / 12.0);
            // The note starts softly and dies away.
            let loud = (since * 20.0).min(1.0) * (1.0 - since / (3.0 * STEP)).powi(2);
            let wave = |times: f32| (since * pitch * times * TAU).sin();
            sum += loud * (wave(1.0) + 0.3 * wave(2.0) + 0.5 * wave(0.5));
        }
        (sum * 7_000.0).clamp(-32_000.0, 32_000.0) as i16
    });
    let sound: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let mut wav = Vec::with_capacity(sound.len() + 44);
    wav.extend(b"RIFF");
    wav.extend((sound.len() as u32 + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    // Plain samples, one channel.
    wav.extend([1, 0, 1, 0]);
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((sound.len() as u32).to_le_bytes());
    wav.extend(sound);
    wav
}

/// kjk's library for the code of mods, `mod_abi`, as one file. In kjk's source code each of
/// its modules has a file of its own.
pub fn module_library() -> Vec<u8> {
    macro_rules! module {
        ($name:literal) => {
            (
                $name,
                include_str!(concat!("../../mod_abi/src/", $name, ".rs")),
            )
        };
    }
    let modules = [
        module!("campaign"),
        module!("faction"),
        module!("interact"),
        module!("interop"),
        module!("pilots"),
        module!("providers"),
        module!("screens"),
        module!("sim_v7"),
        module!("space"),
        module!("vehicle"),
        module!("view"),
        module!("view_vehicle"),
        module!("wasm"),
    ];
    let mut library = String::new();
    for line in include_str!("../../mod_abi/src/lib.rs").lines() {
        let name = line.strip_prefix("pub mod ");
        let name = name.and_then(|rest| rest.strip_suffix(';'));
        let module = name.and_then(|name| modules.iter().find(|(known, _)| *known == name));
        library.push_str(
            line.strip_suffix(';')
                .filter(|_| module.is_some())
                .unwrap_or(line),
        );
        if let Some((_, text)) = module {
            library.push_str(" {\n");
            text.lines().for_each(|line| library.extend([line, "\n"]));
            library.push('}');
        }
        library.push('\n');
    }
    library.into_bytes()
}

/// The module that `templates/mod/code/lib.rs` builds, written by hand: every
/// lightsaber deals 10% more damage. With it, a new mod works on a computer
/// without Rust.
pub fn code_module() -> Vec<u8> {
    /// Where the buffer of the module is in its memory.
    const BUFFER: i32 = 1024;
    const I32: u8 = 0x7F;
    const END: u8 = 0x0B;
    let export = |name: &str, kind: u8, index: u8| {
        let mut entry = vec![name.len() as u8];
        entry.extend(name.bytes());
        entry.extend([kind, index]);
        entry
    };
    let function = |code: Vec<u8>| {
        // The function has no variables of its own.
        let mut body = vec![code.len() as u8 + 2, 0];
        body.extend(code);
        body.push(END);
        body
    };
    let on_damage = [
        // If the byte at `delivery` says lightsaber.
        &[0x20, 0, 0x2D, 0, 23][..],
        &number(4),
        &[0x46, 0x04, 0x40],
        // Multiply the factor by 110 and divide it by 100.
        &[0x20, 2, 0x20, 2, 0x28, 2, 0],
        &number(110),
        &[0x6C],
        &number(100),
        &[0x6E, 0x36, 2, 0, END],
        &number(0),
    ]
    .concat();
    let mut module = b"\0asm\x01\0\0\0".to_vec();
    let sections: [(u8, Vec<Vec<u8>>); 5] = [
        // The kinds of functions.
        (
            1,
            vec![
                vec![0x60, 4, I32, I32, I32, I32, 1, I32],
                vec![0x60, 0, 0],
                vec![0x60, 0, 1, I32],
            ],
        ),
        // The kind of each function.
        (3, vec![vec![0], vec![1], vec![2], vec![2]]),
        // One page of memory, which cannot grow.
        (5, vec![vec![1, 1, 1]]),
        (
            7,
            vec![
                export("memory", 2, 0),
                export("kjk_on_damage", 0, 0),
                export(mod_abi::wasm::EXPORT_INIT, 0, 1),
                export(mod_abi::wasm::EXPORT_ABI_VERSION, 0, 2),
                export(mod_abi::wasm::EXPORT_IO, 0, 3),
            ],
        ),
        (
            10,
            vec![
                function(on_damage),
                function(Vec::new()),
                function(number(mod_abi::wasm::ABI_VERSION as i32)),
                function(number(BUFFER)),
            ],
        ),
    ];
    for (id, entries) in sections {
        let content = entries.concat();
        module.extend([id, content.len() as u8 + 1, entries.len() as u8]);
        module.extend(content);
    }
    module
}

/// The instruction that puts `value` on the stack, `i32.const`.
fn number(value: i32) -> Vec<u8> {
    let mut code = vec![0x41];
    let mut rest = value;
    loop {
        let byte = (rest & 0x7F) as u8;
        rest >>= 7;
        // The highest bit of the last byte is the sign.
        if (rest == 0 && byte & 0x40 == 0) || (rest == -1 && byte & 0x40 != 0) {
            code.push(byte);
            return code;
        }
        code.push(byte | 0x80);
    }
}
