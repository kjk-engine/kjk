//! Lines of text on the tools' pictures, in the system's own font. A system
//! without a font gets the pictures without text.

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont as _, point};
use image::{Rgb, RgbImage};

pub struct Writer(Option<FontVec>);

impl Writer {
    pub fn new() -> Writer {
        Writer(
            fonts::system()
                .ok()
                .and_then(|fonts| FontVec::try_from_vec_and_index(fonts.text.bytes, 0).ok()),
        )
    }

    pub fn width(&self, text: &str, size: f32) -> f32 {
        let Some(font) = &self.0 else { return 0.0 };
        let font = font.as_scaled(PxScale::from(size));
        text.chars().map(|c| font.h_advance(font.glyph_id(c))).sum()
    }

    /// Writes `text` with its top left corner at `at`.
    pub fn write(&self, to: &mut RgbImage, at: (f32, f32), size: f32, ink: [u8; 3], text: &str) {
        let Some(font) = &self.0 else { return };
        let scaled = font.as_scaled(PxScale::from(size));
        let mut x = at.0;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            let glyph = id.with_scale_and_position(size, point(x, at.1 + scaled.ascent()));
            x += scaled.h_advance(id);
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let corner = outline.px_bounds().min;
            outline.draw(|dx, dy, cover| {
                blend(
                    to,
                    (corner.x as i32 + dx as i32, corner.y as i32 + dy as i32),
                    ink,
                    cover,
                );
            });
        }
    }

    /// Writes `text` over a dark plate, its middle at `at`.
    pub fn label(&self, to: &mut RgbImage, at: (f32, f32), size: f32, ink: [u8; 3], text: &str) {
        let wide = self.width(text, size);
        let left = (at.0 - wide / 2.0).clamp(4.0, (to.width() as f32 - wide - 4.0).max(4.0));
        let top = (at.1 - size / 2.0).clamp(2.0, (to.height() as f32 - size - 4.0).max(2.0));
        if self.0.is_some() {
            for y in (top as i32 - 2)..(top + size) as i32 + 3 {
                for x in (left as i32 - 5)..(left + wide) as i32 + 5 {
                    blend(to, (x, y), [12, 12, 14], 0.72);
                }
            }
        }
        self.write(to, (left, top), size, ink, text);
    }
}

pub fn blend(to: &mut RgbImage, (x, y): (i32, i32), ink: [u8; 3], share: f32) {
    if x < 0 || y < 0 || x as u32 >= to.width() || y as u32 >= to.height() {
        return;
    }
    let Rgb(had) = to.get_pixel_mut(x as u32, y as u32);
    for (had, ink) in had.iter_mut().zip(ink) {
        *had = (f32::from(*had) + (f32::from(ink) - f32::from(*had)) * share.clamp(0.0, 1.0)) as u8;
    }
}

/// A line of `wide` pixels from `a` to `b`.
pub fn line(to: &mut RgbImage, a: (f32, f32), b: (f32, f32), wide: f32, ink: [u8; 3]) {
    let steps = (b.0 - a.0).hypot(b.1 - a.1).ceil().max(1.0) as i32;
    let half = (wide / 2.0).max(0.5);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        dot(
            to,
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
            half,
            ink,
        );
    }
}

pub fn dot(to: &mut RgbImage, at: (f32, f32), radius: f32, ink: [u8; 3]) {
    let r = radius.ceil() as i32;
    for y in -r..=r {
        for x in -r..=r {
            if ((x * x + y * y) as f32) <= radius * radius + 0.3 {
                blend(
                    to,
                    (at.0.round() as i32 + x, at.1.round() as i32 + y),
                    ink,
                    1.0,
                );
            }
        }
    }
}
