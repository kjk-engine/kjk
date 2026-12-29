//! The probe of the calculated sky's first table (`tables.rs`), read back
//! from a graphics card.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::render_resource::{
    BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, Origin3d,
    PollType, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use kjk_game::sky_file::Sky;
use kjk_game::sky_now::{Sun, Suns};

use crate::tables::{self, Air, Made, THROUGH_SIZE, Wanted};
use crate::{SHADERS, SKY_TABLE, sky_table};

/// 1.0 and 0.9 as half floats. Positive half floats sort like their bits.
const WHOLE: u16 = 0x3c00;
const NINE_TENTHS: u16 = 0x3b33;

pub(crate) fn probes() -> kjk_game::systems::Checks {
    vec![("the_first_row_loses_no_light", first_row())]
}

fn first_row() -> Result<String, String> {
    if let Some(why) = kjk_game::video_memory::no_card() {
        return Ok(format!("{why}, so there is nothing to see"));
    }
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            })
            // The renderer stays on this thread, where its table can be read.
            .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>()
            .disable::<bevy::log::LogPlugin>()
            .disable::<bevy::winit::WinitPlugin>(),
    );
    let limit = Duration::from_secs(60);
    let started = Instant::now();
    while app.plugins_state() == bevy::app::PluginsState::Adding {
        if started.elapsed() > limit {
            return Err("the renderer did not start within 60 seconds".into());
        }
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    for shader in SHADERS {
        shader.load(&mut app);
    }
    let _ = (app.world_mut().resource_mut::<Assets<Image>>()).insert(&SKY_TABLE, sky_table());
    tables::add(&mut app);
    app.finish();
    app.cleanup();

    // Air as dusty as the Courtyard's, whose sky shows the row most.
    let mut sky = Sky::default();
    sky.air.dust = 24.0;
    let suns = Suns {
        first: Some(Sun {
            way: Vec3::new(0.0, 0.18, -0.98).normalize(),
            colour: Vec3::ONE,
        }),
        ..default()
    };
    app.insert_resource(Wanted(Some(Air::of(&sky, &suns))));
    let through = loop {
        app.update();
        let made = (app.get_sub_app(RenderApp)).and_then(|app| app.world().get_resource::<Made>());
        if let Some(through) = made.and_then(Made::through) {
            break through.clone();
        }
        if started.elapsed() > limit {
            return Err("the sky's tables were not made within 60 seconds".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };

    let world = app.sub_app(RenderApp).world();
    let device = world.resource::<RenderDevice>();
    let row = THROUGH_SIZE.x * 8;
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("sky_through_probe"),
        size: u64::from(row * 2),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        TexelCopyTextureInfo {
            texture: through.texture(),
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        Extent3d {
            width: THROUGH_SIZE.x,
            height: 2,
            depth_or_array_layers: 1,
        },
    );
    world.resource::<RenderQueue>().submit([encoder.finish()]);
    let (done, mapped) = channel();
    let slice = buffer.slice(..);
    slice.map_async(MapMode::Read, move |result| {
        let _ = done.send(result);
    });
    (device.poll(PollType::wait_indefinitely())).map_err(|error| error.to_string())?;
    (mapped.recv().map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
    let bytes = (slice.get_mapped_range())
        .map_err(|error| error.to_string())?
        .to_vec();
    let texels: Vec<[u16; 3]> = (bytes.as_chunks::<8>().0.iter())
        .map(|texel| [0, 2, 4].map(|at| u16::from_le_bytes([texel[at], texel[at + 1]])))
        .collect();
    let (first, second) = texels.split_at(THROUGH_SIZE.x as usize);
    let whole = (first.iter()).filter(|texel| **texel == [WHOLE; 3]).count();
    if whole != first.len() {
        return Err(format!(
            "{whole} of the first row's {} texels say that no light is lost, and all must",
            first.len()
        ));
    }
    if !(second.iter().flatten()).all(|part| *part < NINE_TENTHS) {
        return Err(
            "the second row says that dusty air takes less than a tenth of the light".into(),
        );
    }
    Ok(format!(
        "all {whole} texels of the first row say that no light is lost, and the second row keeps the air's own values"
    ))
}
