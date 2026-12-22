use crate::{
    render_asset::{AssetExtractionError, PrepareAssetError, RenderAsset},
    render_resource::{DefaultImageSampler, Sampler, Texture, TextureView},
    renderer::{RenderDevice, RenderQueue},
};
use bevy_asset::{AssetId, RenderAssetUsages};
use bevy_ecs::system::{lifetimeless::SRes, SystemParamItem};
use bevy_image::{Image, ImageSampler};
use bevy_log::warn;
use bevy_math::{AspectRatio, UVec2};
use core::sync::atomic::{AtomicU64, Ordering};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError, RwLock},
};
use wgpu::{
    util::TextureDataOrder, ErrorFilter, Extent3d, Origin3d, TexelCopyBufferLayout,
    TexelCopyTextureInfo, TextureAspect, TextureDimension, TextureFormat, TextureUsages,
};
use wgpu_types::{TextureDescriptor, TextureViewDescriptor};

/// kjk: asked before a texture is made from an image's data, with the
/// number of bytes the data takes. It answers false when the graphics card
/// has no room for that many bytes under the program's video memory budget.
pub type TextureRoom = fn(u64) -> bool;

static TEXTURE_ROOM: RwLock<Option<TextureRoom>> = RwLock::new(None);

/// kjk: sets the check that every texture made from an image's data passes
/// first (`TextureRoom`), or takes it away with `None`. Without a check, only
/// the graphics driver decides whether a texture fits.
pub fn set_texture_room(room: Option<TextureRoom>) {
    *TEXTURE_ROOM.write().unwrap_or_else(PoisonError::into_inner) = room;
}

fn has_room(bytes: u64) -> bool {
    let room = *TEXTURE_ROOM.read().unwrap_or_else(PoisonError::into_inner);
    room.is_none_or(|room| room(bytes))
}

/// kjk: what the renderer tells the program about the textures it makes
/// from images (`set_texture_events`).
#[derive(Clone, Copy)]
pub struct TextureEvents {
    /// Called for every texture made from an image's data.
    pub made: fn(TextureMade),
    /// Called when a texture did not fit, either because the driver refused
    /// it or because the budget had no room for it.
    pub not_fitted: fn(),
}

/// kjk: a texture made from an image's data.
#[derive(Clone, Copy, Debug)]
pub struct TextureMade {
    pub id: AssetId<Image>,
    /// The size the texture was made at.
    pub size: Extent3d,
    /// The bytes of the data the texture was made from.
    pub bytes: u64,
    /// The bytes of the image's whole data, before any level was left out.
    pub asked_bytes: u64,
    /// How many of the image's largest mip levels were left out to make it
    /// fit (0 for a texture made whole).
    pub dropped: u32,
}

static TEXTURE_EVENTS: RwLock<Option<TextureEvents>> = RwLock::new(None);

/// kjk: sets what the renderer tells the program about the textures it
/// makes from images, or takes it away with `None`.
pub fn set_texture_events(events: Option<TextureEvents>) {
    *TEXTURE_EVENTS
        .write()
        .unwrap_or_else(PoisonError::into_inner) = events;
}

fn events() -> Option<TextureEvents> {
    *TEXTURE_EVENTS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
}

/// kjk: tells the program that `id`'s texture was made from `made`, which is
/// `image` with `dropped` of its largest levels left out.
fn tell_made(id: AssetId<Image>, image: &Image, made: &Image, dropped: u32) {
    let bytes = |image: &Image| image.data.as_ref().map_or(0, Vec::len) as u64;
    if let Some(events) = events() {
        (events.made)(TextureMade {
            id,
            size: made.texture_descriptor.size,
            bytes: bytes(made),
            asked_bytes: bytes(image),
            dropped,
        });
    }
}

/// kjk: how many textures were made smaller than their image so that they
/// fit in video memory, since the program started.
pub fn textures_reduced() -> u64 {
    REDUCED.load(Ordering::Relaxed)
}

/// kjk: how many times a texture did not fit in video memory, either because
/// the driver refused it or because the budget had no room for it.
pub fn textures_not_fitted() -> u64 {
    NOT_FITTED.load(Ordering::Relaxed)
}

static REDUCED: AtomicU64 = AtomicU64::new(0);
static NOT_FITTED: AtomicU64 = AtomicU64::new(0);

/// kjk: the images whose texture did not fit, by id, with the number of
/// frames each has waited for memory to be freed.
static WAITING: LazyLock<Mutex<HashMap<AssetId<Image>, u8>>> = LazyLock::new(Mutex::default);

/// kjk: the frames an image whose texture did not fit waits before it is
/// made smaller. When the party changes area, the new area's images are
/// added in the same frame as the old area's entities are despawned. The
/// old images and the materials that use them are removed from the render
/// world one or two frames later, and the graphics card frees their
/// textures only once the frames that still draw with them are done.
const WAIT_FRAMES: u8 = 4;

/// kjk: under the budget, an image is made smaller until its longest side
/// is this many texels. A smaller one is made whatever the budget says, and
/// only the driver can refuse it. At 256 texels, room lightmaps, icons,
/// cut-out variants and effect textures stay sharp. Many of them have no key
/// from which `game_render::vram_pressure` could make them whole again, and
/// all of them together take only a few MiB.
const SMALLEST_SIDE_UNDER_BUDGET: u32 = 256;

/// kjk: how many reduced textures are named in the log, one line each.
const REDUCED_LOGGED: u64 = 16;

/// The GPU-representation of an [`Image`].
/// Consists of the [`Texture`], its [`TextureView`] and the corresponding [`Sampler`], and the texture's size.
#[derive(Debug, Clone)]
pub struct GpuImage {
    pub texture: Texture,
    pub texture_view: TextureView,
    pub sampler: Sampler,
    pub texture_descriptor: TextureDescriptor<Option<&'static str>, &'static [TextureFormat]>,
    pub texture_view_descriptor: Option<TextureViewDescriptor<Option<&'static str>>>,
    pub had_data: bool,
}

impl RenderAsset for GpuImage {
    type SourceAsset = Image;
    type Param = (
        SRes<RenderDevice>,
        SRes<RenderQueue>,
        SRes<DefaultImageSampler>,
    );

    #[inline]
    fn asset_usage(image: &Self::SourceAsset) -> RenderAssetUsages {
        image.asset_usage
    }

    fn take_gpu_data(
        source: &mut Self::SourceAsset,
        previous_gpu_asset: Option<&Self>,
    ) -> Result<Self::SourceAsset, AssetExtractionError> {
        let data = source.data.take();

        // check if this image originally had data and no longer does, that implies it
        // has already been extracted
        let valid_upload = data.is_some() || previous_gpu_asset.is_none_or(|prev| !prev.had_data);

        valid_upload
            .then(|| Self::SourceAsset {
                data,
                ..source.clone()
            })
            .ok_or(AssetExtractionError::AlreadyExtracted)
    }

    #[inline]
    fn byte_len(image: &Self::SourceAsset) -> Option<usize> {
        image.data.as_ref().map(Vec::len)
    }

    fn unload_asset(id: AssetId<Self::SourceAsset>, _: &mut SystemParamItem<Self::Param>) {
        stop_waiting(id);
    }

    /// Converts the extracted image into a [`GpuImage`].
    ///
    /// kjk: a texture the graphics card has no memory for does not end the
    /// program. The image waits `WAIT_FRAMES` frames for memory to be freed,
    /// and is then made without its largest mip levels, one level at a time,
    /// until it fits (`fitted_texture`). An image without data, such as a
    /// render target, waits until it fits.
    fn prepare_asset(
        image: Self::SourceAsset,
        id: AssetId<Self::SourceAsset>,
        (render_device, render_queue, default_sampler): &mut SystemParamItem<Self::Param>,
        previous_asset: Option<&Self>,
    ) -> Result<Self, PrepareAssetError<Self::SourceAsset>> {
        let had_data = image.data.is_some();
        let mut smaller = None;
        // kjk: whether the previous texture is written into, so that its view
        // is kept only then.
        let mut reused = false;
        let texture = if let Some(prev) = previous_asset
            && prev.texture_descriptor == image.texture_descriptor
            && (!had_data
                || prev
                    .texture_descriptor
                    .usage
                    .contains(TextureUsages::COPY_DST))
            && let Some(block_bytes) = image.texture_descriptor.format.block_copy_size(None)
        {
            if let Some(ref data) = image.data {
                // kjk: the copy of the data takes memory that the driver can
                // refuse too. The image then waits, as a texture that did
                // not fit waits, and the program is told of the new data.
                let scope = render_device
                    .wgpu_device()
                    .push_error_scope(ErrorFilter::OutOfMemory);
                write_every_level(
                    render_queue,
                    &prev.texture,
                    &image.texture_descriptor,
                    image.data_order,
                    block_bytes,
                    data,
                );
                if refused(scope) {
                    not_fitted(id, render_device);
                    return Err(PrepareAssetError::RetryNextUpdate(image));
                }
                stop_waiting(id);
                tell_made(id, &image, &image, 0);
            }
            reused = true;

            if !image.copy_on_resize {
                // TODO else could clear here? probably not necessary as textures without data are only useful as render
                // targets and will normally be overwritten immediately anyway
            }

            // reuse previous texture
            prev.texture.clone()
        } else if image.data.is_some() {
            let Some((texture, reduced)) = fitted_texture(&image, id, render_device, render_queue)
            else {
                return Err(PrepareAssetError::RetryNextUpdate(image));
            };
            smaller = reduced;
            texture
        } else {
            let Some(new_texture) = made(render_device, &image.texture_descriptor) else {
                not_fitted(id, render_device);
                return Err(PrepareAssetError::RetryNextUpdate(image));
            };
            stop_waiting(id);
            if image.copy_on_resize {
                if let Some(previous) = previous_asset {
                    let mut command_encoder =
                        render_device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("copy_image_on_resize"),
                        });
                    let copy_size = Extent3d {
                        width: image
                            .texture_descriptor
                            .size
                            .width
                            .min(previous.texture_descriptor.size.width),
                        height: image
                            .texture_descriptor
                            .size
                            .height
                            .min(previous.texture_descriptor.size.height),
                        depth_or_array_layers: image
                            .texture_descriptor
                            .size
                            .depth_or_array_layers
                            .min(previous.texture_descriptor.size.depth_or_array_layers),
                    };

                    command_encoder.copy_texture_to_texture(
                        previous.texture.as_image_copy(),
                        new_texture.as_image_copy(),
                        copy_size,
                    );
                    render_queue.submit([command_encoder.finish()]);
                } else {
                    warn!("No previous asset to copy from for image: {:?}", image);
                }
            }
            new_texture
        };
        // kjk: a texture made smaller is described as it was made, so that a
        // later image of the full size makes a new texture instead of
        // writing into this one.
        let image = smaller.unwrap_or(image);

        // kjk: a view is kept only with the texture it views. A texture made
        // anew, for example one reduced to the size of the previous one, got
        // the previous texture's view, so it was never drawn.
        let texture_view = if reused
            && let Some(prev) = previous_asset.as_ref()
            && prev.texture_view_descriptor == image.texture_view_descriptor
        {
            prev.texture_view.clone()
        } else {
            image
                .texture_view_descriptor
                .as_ref()
                .map(|desc| texture.create_view(desc))
                .unwrap_or_else(|| texture.create_view(&TextureViewDescriptor::default()))
        };
        let sampler = match image.sampler {
            ImageSampler::Default => (***default_sampler).clone(),
            ImageSampler::Descriptor(descriptor) => {
                render_device.create_sampler(&descriptor.as_wgpu())
            }
        };

        Ok(GpuImage {
            texture,
            texture_view,
            sampler,
            texture_descriptor: image.texture_descriptor,
            texture_view_descriptor: image.texture_view_descriptor,
            had_data,
        })
    }
}

/// Writes `data` into every mip level and layer of `texture`, in the order
/// `order` gives, as wgpu's `create_texture_with_data` does for a new
/// texture. A replaced image with mipmaps or layers was written whole into
/// mip level 0 as if it had neither, so its second layer took the first
/// layer's mipmaps.
fn write_every_level(
    queue: &RenderQueue,
    texture: &Texture,
    desc: &TextureDescriptor<Option<&'static str>, &'static [TextureFormat]>,
    order: TextureDataOrder,
    block_bytes: u32,
    data: &[u8],
) {
    let (block_width, block_height) = desc.format.block_dimensions();
    let layers = desc.array_layer_count();
    let (outer, inner) = match order {
        TextureDataOrder::LayerMajor => (layers, desc.mip_level_count),
        TextureDataOrder::MipMajor => (desc.mip_level_count, layers),
    };
    let mut offset = 0usize;
    for o in 0..outer {
        for i in 0..inner {
            let (layer, mip) = match order {
                TextureDataOrder::LayerMajor => (o, i),
                TextureDataOrder::MipMajor => (i, o),
            };
            let Some(mut mip_size) = desc.mip_level_size(mip) else {
                return;
            };
            if desc.dimension != TextureDimension::D3 {
                mip_size.depth_or_array_layers = 1;
            }
            let physical = mip_size.physical_size(desc.format);
            let width_blocks = physical.width / block_width;
            let height_blocks = physical.height / block_height;
            let bytes_per_row = width_blocks * block_bytes;
            let size = (bytes_per_row * height_blocks * mip_size.depth_or_array_layers) as usize;
            let Some(part) = data.get(offset..offset + size) else {
                warn!("an image's data is shorter than its mip levels and layers");
                return;
            };
            queue.write_texture(
                TexelCopyTextureInfo {
                    texture,
                    mip_level: mip,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: TextureAspect::All,
                },
                part,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height_blocks),
                },
                physical,
            );
            offset += size;
        }
    }
}

/// kjk: the texture of `image`, which has data, and the smaller image it was
/// made from when the full one did not fit. `None` while the image waits for
/// memory to be freed (`WAIT_FRAMES`), and when not even its smallest level
/// fits, in which case it waits and is tried again.
///
/// An image fits when the budget has room for it (`TextureRoom`) and the
/// driver makes its texture. After the wait, the image is tried without its
/// largest level, then without its two largest, and so on. Once its longest
/// side is `SMALLEST_SIDE_UNDER_BUDGET` texels or less, or it has no smaller
/// level left, only the driver decides. A texture made at the size asked
/// for is made exactly as `create_texture_with_data` makes it.
fn fitted_texture(
    image: &Image,
    id: AssetId<Image>,
    device: &RenderDevice,
    queue: &RenderQueue,
) -> Option<(Texture, Option<Image>)> {
    let smallest = |image: &Image| {
        let desc = &image.texture_descriptor;
        desc.size.width.max(desc.size.height) <= SMALLEST_SIDE_UNDER_BUDGET
            || smaller_size(desc, 1).is_none()
    };
    let fits = |image: &Image| {
        let bytes = image.data.as_ref().map_or(0, Vec::len) as u64;
        if !has_room(bytes) && !smallest(image) {
            return None;
        }
        made_with_data(device, queue, image)
    };
    if let Some(texture) = fits(image) {
        stop_waiting(id);
        tell_made(id, image, image, 0);
        return Some((texture, None));
    }
    if waited(id) < WAIT_FRAMES {
        not_fitted(id, device);
        return None;
    }
    let mut dropped = 1;
    while let Some(smaller) = without_top_levels(image, dropped) {
        if let Some(texture) = fits(&smaller) {
            stop_waiting(id);
            note_reduced(image, &smaller);
            tell_made(id, image, &smaller, dropped);
            return Some((texture, Some(smaller)));
        }
        dropped += 1;
    }
    // Not even the smallest level fits: the image waits again.
    stop_waiting(id);
    not_fitted(id, device);
    None
}

/// kjk: the frames `id` has waited for memory so far.
fn waited(id: AssetId<Image>) -> u8 {
    let waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.get(&id).copied().unwrap_or(0)
}

fn stop_waiting(id: AssetId<Image>) {
    let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.remove(&id);
}

/// kjk: notes that `id`'s texture did not fit this frame, tells the program
/// so that it frees what the player cannot see, and lets the graphics card
/// finish the frames it was given (`RenderDevice::settle`), so that the
/// textures they still drew with are freed before the next try.
fn not_fitted(id: AssetId<Image>, device: &RenderDevice) {
    NOT_FITTED.fetch_add(1, Ordering::Relaxed);
    {
        let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
        let frames = waiting.entry(id).or_insert(0);
        *frames = frames.saturating_add(1);
    }
    if let Some(events) = events() {
        (events.not_fitted)();
    }
    device.settle();
}

fn note_reduced(image: &Image, smaller: &Image) {
    let count = REDUCED.fetch_add(1, Ordering::Relaxed) + 1;
    if count > REDUCED_LOGGED {
        return;
    }
    let (asked, made) = (
        image.texture_descriptor.size,
        smaller.texture_descriptor.size,
    );
    warn!(
        target: "video_memory",
        "a texture of {}x{} did not fit in video memory, so it is drawn at {}x{}{}",
        asked.width,
        asked.height,
        made.width,
        made.height,
        if count == REDUCED_LOGGED {
            " (further reductions are counted but not logged)"
        } else {
            ""
        }
    );
}

/// kjk: true when the out-of-memory error scope caught a refusal, which the
/// program is then told of (`note_refusal`).
fn refused(scope: wgpu::ErrorScopeGuard) -> bool {
    let refused = crate::renderer::refused(scope);
    if refused {
        crate::renderer::note_refusal();
    }
    refused
}

/// kjk: a texture described by `desc`, or `None` when the driver has no
/// memory for it. The refusal is caught, so it does not end the program.
fn made(
    device: &RenderDevice,
    desc: &TextureDescriptor<Option<&'static str>, &'static [TextureFormat]>,
) -> Option<Texture> {
    let scope = device
        .wgpu_device()
        .push_error_scope(ErrorFilter::OutOfMemory);
    let texture = device.create_texture(desc);
    (!refused(scope)).then_some(texture)
}

/// kjk: the texture of `image` with its data written, as wgpu's
/// `create_texture_with_data` makes it, or `None` when the driver has no
/// memory for the texture or for the copy of its data. A texture whose data
/// the driver had no memory for is destroyed at once, so that its memory is
/// free for the next, smaller try in the same frame.
fn made_with_data(device: &RenderDevice, queue: &RenderQueue, image: &Image) -> Option<Texture> {
    let data = image.data.as_ref()?;
    let mut desc = image.texture_descriptor.clone();
    desc.usage |= TextureUsages::COPY_DST;
    let texture = made(device, &desc)?;
    let block_bytes = desc.format.block_copy_size(None).unwrap_or(4);
    let scope = device
        .wgpu_device()
        .push_error_scope(ErrorFilter::OutOfMemory);
    write_every_level(queue, &texture, &desc, image.data_order, block_bytes, data);
    if refused(scope) {
        texture.destroy();
        return None;
    }
    Some(texture)
}

/// kjk: `image` without its `dropped` largest mip levels, so that each side
/// is halved `dropped` times, with the data of the levels kept. `None` when
/// the image has no data, is not two-dimensional, has no more levels to
/// lose, or would no longer be made of whole blocks of its format.
pub fn without_top_levels(image: &Image, dropped: u32) -> Option<Image> {
    let desc = &image.texture_descriptor;
    let data = image.data.as_ref()?;
    let size = smaller_size(desc, dropped)?;
    let block_bytes = desc.format.block_copy_size(None)? as usize;
    let (block_width, block_height) = desc.format.block_dimensions();
    let level_bytes = |mip: u32| {
        let mut size = desc.mip_level_size(mip)?;
        size.depth_or_array_layers = 1;
        let physical = size.physical_size(desc.format);
        Some(
            (physical.width / block_width * (physical.height / block_height)) as usize
                * block_bytes,
        )
    };
    let levels = (0..desc.mip_level_count)
        .map(level_bytes)
        .collect::<Option<Vec<usize>>>()?;
    let layers = desc.array_layer_count() as usize;
    let chain: usize = levels.iter().sum();
    let lost: usize = levels[..dropped as usize].iter().sum();
    if data.len() != chain * layers {
        return None;
    }
    let kept = match image.data_order {
        TextureDataOrder::LayerMajor => {
            let mut kept = Vec::with_capacity((chain - lost) * layers);
            for layer in data.chunks_exact(chain) {
                kept.extend_from_slice(&layer[lost..]);
            }
            kept
        }
        TextureDataOrder::MipMajor => data[lost * layers..].to_vec(),
    };
    let mut texture_descriptor = desc.clone();
    texture_descriptor.size = Extent3d {
        depth_or_array_layers: desc.size.depth_or_array_layers,
        ..size
    };
    texture_descriptor.mip_level_count = desc.mip_level_count - dropped;
    let texture_view_descriptor = image.texture_view_descriptor.clone().map(|mut view| {
        view.base_mip_level = view.base_mip_level.saturating_sub(dropped);
        view.mip_level_count = view
            .mip_level_count
            .map(|count| count.min(texture_descriptor.mip_level_count - view.base_mip_level));
        view
    });
    Some(Image {
        data: Some(kept),
        data_order: image.data_order,
        texture_descriptor,
        sampler: image.sampler.clone(),
        texture_view_descriptor,
        asset_usage: image.asset_usage,
        copy_on_resize: image.copy_on_resize,
    })
}

/// kjk: the size of the largest level left when a texture described by
/// `desc` loses its `dropped` largest levels (`without_top_levels`).
fn smaller_size(
    desc: &TextureDescriptor<Option<&'static str>, &'static [TextureFormat]>,
    dropped: u32,
) -> Option<Extent3d> {
    if dropped == 0
        || dropped >= desc.mip_level_count
        || desc.dimension != TextureDimension::D2
        || desc.format.block_copy_size(None).is_none()
    {
        return None;
    }
    let (block_width, block_height) = desc.format.block_dimensions();
    let size = desc.mip_level_size(dropped)?;
    (size.width.is_multiple_of(block_width) && size.height.is_multiple_of(block_height))
        .then_some(size)
}

impl GpuImage {
    /// Returns the aspect ratio (width / height) of a 2D image.
    #[inline]
    pub fn aspect_ratio(&self) -> AspectRatio {
        AspectRatio::try_from_pixels(
            self.texture_descriptor.size.width,
            self.texture_descriptor.size.height,
        )
        .expect(
            "Failed to calculate aspect ratio: Image dimensions must be positive, non-zero values",
        )
    }

    /// Returns the size of a 2D image.
    #[inline]
    pub fn size_2d(&self) -> UVec2 {
        UVec2::new(
            self.texture_descriptor.size.width,
            self.texture_descriptor.size.height,
        )
    }

    /// Gets the view format of this image.
    /// If the view format is not explicitly provided, falls back to the base image format
    #[inline]
    pub fn view_format(&self) -> TextureFormat {
        self.texture_view_descriptor
            .as_ref()
            .and_then(|view_desc| view_desc.format)
            .unwrap_or(self.texture_descriptor.format)
    }
}
