//! The small pictures on the creator's buttons. A thread of their own makes
//! them, so the window does not wait.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};

use bevy_egui::egui;
use egui::ColorImage;

use super::look::Rgba;

/// Makes one picture.
pub(super) type Make = Box<dyn FnOnce() -> Option<ColorImage> + Send>;

#[derive(Default)]
pub(super) struct Tiles {
    ready: HashMap<String, egui::TextureHandle>,
    asked: HashSet<String>,
    line: Option<Line>,
}

struct Line {
    send: Sender<(String, Make)>,
    done: Mutex<Receiver<(String, ColorImage)>>,
}

impl Line {
    fn start() -> Self {
        let (send, orders) = channel::<(String, Make)>();
        let (back, done) = channel();
        std::thread::Builder::new()
            .name("creator pictures".into())
            .spawn(move || {
                for (name, make) in orders {
                    if let Some(picture) = make()
                        && back.send((name, picture)).is_err()
                    {
                        return;
                    }
                }
            })
            .ok();
        Self {
            send,
            done: Mutex::new(done),
        }
    }
}

impl Tiles {
    /// Takes the pictures that are finished.
    pub(super) fn collect(&mut self, ctx: &egui::Context) {
        let Some(line) = &self.line else { return };
        let done = line.done.lock().unwrap_or_else(PoisonError::into_inner);
        while let Ok((name, picture)) = done.try_recv() {
            let texture = ctx.load_texture(&name, picture, egui::TextureOptions::LINEAR);
            self.ready.insert(name, texture);
        }
    }

    /// The picture `name`. The first call asks for it with `make`.
    pub(super) fn get(
        &mut self,
        name: &str,
        make: impl FnOnce() -> Make,
    ) -> Option<&egui::TextureHandle> {
        if !self.ready.contains_key(name) && self.asked.insert(name.to_string()) {
            let line = self.line.get_or_insert_with(Line::start);
            let _ = line.send.send((name.to_string(), make()));
        }
        self.ready.get(name)
    }
}

/// A picture file as a small picture on a colour: the part `from` to `to` of
/// it, in shares of its sides.
pub(super) fn of_file(
    path: PathBuf,
    (from, to): ([f32; 2], [f32; 2]),
    size: [usize; 2],
    ground: [u8; 3],
) -> Make {
    Box::new(move || {
        let picture = Rgba::read(&path).ok()?;
        Some(shrunk(&picture, (from, to), size, ground))
    })
}

fn shrunk(
    picture: &Rgba,
    (from, to): ([f32; 2], [f32; 2]),
    size: [usize; 2],
    ground: [u8; 3],
) -> ColorImage {
    let sides = [picture.width, picture.height];
    let edge = |axis: usize, at: usize| {
        let share = from[axis] + (to[axis] - from[axis]) * at as f32 / size[axis] as f32;
        ((share * sides[axis] as f32) as usize).min(sides[axis])
    };
    let mut out = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        let rows = edge(1, y)..edge(1, y + 1).max(edge(1, y) + 1).min(sides[1]);
        for x in 0..size[0] {
            let columns = edge(0, x)..edge(0, x + 1).max(edge(0, x) + 1).min(sides[0]);
            let (mut sum, mut count) = ([0.0f32; 3], 0.0f32);
            for row in rows.clone() {
                for column in columns.clone() {
                    let at = (row * picture.width + column) * 4;
                    let texel = &picture.data[at..at + 4];
                    let share = f32::from(texel[3]) / 255.0;
                    for axis in 0..3 {
                        sum[axis] += f32::from(texel[axis]) * share
                            + f32::from(ground[axis]) * (1.0 - share);
                    }
                    count += 1.0;
                }
            }
            let color = sum.map(|x| (x / count.max(1.0)) as u8);
            out.push(egui::Color32::from_rgb(color[0], color[1], color[2]));
        }
    }
    ColorImage::new(size, out)
}
