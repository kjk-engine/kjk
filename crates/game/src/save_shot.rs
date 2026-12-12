//! The screenshot a save shows on the save screens, taken as KOTOR 2 takes
//! it.
//!
//! - As a menu opens during play, over the world or docked beside it, the
//!   window draws the world alone for that frame, with no interface over
//!   it, and the frame is captured (`ui_view::rest_scene` keeps the world
//!   drawn under a menu that covers it for that frame, and
//!   `photo_mode::bare_shot` leaves the interface out). A popup over play,
//!   such as a container's, takes none. The picture is made 480 pixels wide, keeping the
//!   window's shape. A save made on the save screens keeps it, and the
//!   Save screen's new save shows it.
//! - A quick save waits for a picture of its own, taken the same way on the
//!   frame after the key, and is made once the picture is in. A quick save
//!   whose picture does not come within 30 frames is made without one.
//! - An autosave keeps none, and shows its area's loading picture.
//!
//! The picture is written as `screen.png` in the save's folder, beside the
//! save (`sim_host::store`). The screens read it through the interface's
//! assets (`ui::assets::SHOT_PREFIX`).

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::PrimaryWindow;

use crate::save_view::{Asked, SaveRequest};
use crate::ui_view::Ui;

/// How wide a save's screenshot is made, in pixels. Its height keeps the
/// window's shape.
const WIDE: u32 = 480;
/// How many frames a quick save waits for its picture before it is made
/// without one.
const QUICK_WAIT: u32 = 30;

/// A screenshot, `width` by `height` RGBA pixels and pre-encoded PNG bytes
/// prepared off the main thread.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub png: Vec<u8>,
}

/// This frame is captured for a screenshot: the window draws the world
/// alone. Set by `ui_view::rest_scene` on the frame a screen opens during
/// play, and on the frame after a quick save's key.
#[derive(Resource, Debug, Default)]
pub struct Taking(pub bool);

/// The screenshots taken for saves.
#[derive(Resource, Default)]
pub struct SaveShot {
    /// The latest picture, taken as the screens opened. Let go once no
    /// screen is open.
    latest: Option<Arc<Picture>>,
    /// A captured picture not yet taken in (`take_in`). The capture's
    /// observer fills it, a frame or more after the capture was asked.
    arrived: Arc<Mutex<Option<Picture>>>,
    /// A quick save waiting for its picture, and the frames it has waited.
    quick: Option<(Asked, u32)>,
    /// A quick save asked for a picture: the next frame is captured.
    fresh_asked: bool,
    /// The number of the latest picture given to the screens, which names
    /// it (`ui::assets::PICTURE_PREFIX`).
    serial: u32,
}

impl SaveShot {
    /// The picture a save made on the save screens keeps.
    pub(crate) fn latest(&self) -> Option<Arc<Picture>> {
        self.latest.clone()
    }

    /// A quick save, made once its own picture is taken (`take_in`).
    pub(crate) fn quick(&mut self, asked: Asked) {
        self.quick = Some((asked, 0));
        self.fresh_asked = true;
    }

    /// Whether a quick save asked for a picture since the last frame. The
    /// ask is taken: the frame is captured once.
    pub(crate) fn take_fresh(&mut self) -> bool {
        std::mem::take(&mut self.fresh_asked)
    }
}

/// The frame is captured when `Taking` says so: the window's picture, made
/// `WIDE` pixels wide, goes to `SaveShot::arrived`.
fn capture(
    taking: Res<Taking>,
    shot: Res<SaveShot>,
    windows: Query<(), With<PrimaryWindow>>,
    mut commands: Commands,
) {
    if !taking.0 || windows.is_empty() {
        return;
    }
    let arrived = shot.arrived.clone();
    commands.spawn(Screenshot::primary_window()).observe(
        move |captured: On<ScreenshotCaptured>| {
            let image = captured.image.clone();
            let arrived = arrived.clone();
            bevy::tasks::AsyncComputeTaskPool::get()
                .spawn(async move {
                    let Ok(image) = image.try_into_dynamic() else {
                        warn!(target: "saves", "the screenshot for a save could not be read");
                        return;
                    };
                    let (width, height) = (image.width().max(1), image.height().max(1));
                    let high =
                        (u64::from(WIDE) * u64::from(height) / u64::from(width)).max(1) as u32;
                    let small = image
                        .resize_exact(WIDE, high, image::imageops::FilterType::Triangle)
                        .into_rgba8();
                    let mut png = std::io::Cursor::new(Vec::new());
                    if let Err(error) = small.write_to(&mut png, image::ImageFormat::Png) {
                        warn!(target: "saves", "the screenshot for a save could not be encoded: {error}");
                        return;
                    }
                    let picture = Picture {
                        width: small.width(),
                        height: small.height(),
                        rgba: small.into_raw(),
                        png: png.into_inner(),
                    };
                    *arrived
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(picture);
                })
                .detach();
        },
    );
}

/// A captured picture taken in: given to the screens as the picture of a
/// save made now, and kept for one. A quick save waiting for it is made
/// with it. The pictures are let go once no screen is open, so that a save
/// never keeps a picture of an earlier moment.
fn take_in(
    mut shot: ResMut<SaveShot>,
    mut ui: ResMut<Ui>,
    mut request: ResMut<SaveRequest>,
    mut screens: Local<bool>,
) {
    let arrived = shot
        .arrived
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    let ui = &mut *ui;
    if let Some(picture) = arrived {
        let picture = Arc::new(picture);
        // A quick save waiting for a picture is made with this one.
        if let Some((mut asked, _)) = shot.quick.take() {
            asked.shot = Some(picture.clone());
            request.0 = Some(asked);
        }
        shot.serial = shot.serial.wrapping_add(1);
        let name = format!("{}{}", ui::assets::PICTURE_PREFIX, shot.serial);
        if let Some(assets) = ui.assets.as_mut() {
            assets.put_picture(
                name.clone(),
                picture.width,
                picture.height,
                picture.rgba.clone(),
            );
            ui.vm.shot_now = Some(name);
        }
        shot.latest = Some(picture);
    }
    // A quick save whose picture does not come is made without one.
    if let Some((_, waited)) = shot.quick.as_mut() {
        *waited += 1;
    }
    if shot
        .quick
        .as_ref()
        .is_some_and(|(_, waited)| *waited > QUICK_WAIT)
        && let Some((asked, _)) = shot.quick.take()
    {
        warn!(target: "saves", "a quick save is made without its screenshot");
        request.0 = Some(asked);
    }
    let open = ui.stack.is_open();
    if !open && shot.quick.is_none() && shot.latest.is_some() {
        shot.latest = None;
        ui.vm.shot_now = None;
    }
    // The save screens' screenshots are let go once none is open.
    let saves_open = ["save", "load", "solo", "host"]
        .iter()
        .any(|name| ui.stack.has(name));
    if *screens
        && !saves_open
        && let Some(assets) = ui.assets.as_mut()
    {
        assets.release_shots();
    }
    *screens = saves_open;
}

pub struct SaveShotPlugin;

impl Plugin for SaveShotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SaveShot>()
            .init_resource::<Taking>()
            .add_systems(
                Update,
                (capture, take_in)
                    .chain()
                    .after(crate::ui_view::Stepped)
                    .run_if(resource_exists::<Ui>),
            );
    }
}
