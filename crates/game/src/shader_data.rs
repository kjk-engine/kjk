//! kjk's `ShaderBuffer` contents. Bevy 0.20's `ShaderBuffer` holds plain
//! bytes and no longer lays out a `ShaderType` value itself. These helpers
//! lay a value out with encase as a storage buffer, as Bevy 0.19's
//! `ShaderBuffer::from` and `ShaderBuffer::set_data` did, so the shaders read
//! the same bytes as before.

use bevy::asset::RenderAssetUsages;
use bevy::platform::collections::AlignedVec;
use bevy::render::render_resource::ShaderType;
use bevy::render::render_resource::encase::StorageBuffer;
use bevy::render::render_resource::encase::internal::WriteInto;
use bevy::render::storage::{ShaderBuffer, ShaderBufferData};

/// `value` laid out as a storage buffer.
pub fn encoded<T: ShaderType + WriteInto>(value: &T) -> Vec<u8> {
    let size = value.size().get() as usize;
    let mut buffer = StorageBuffer::new(Vec::with_capacity(size));
    buffer
        .write(value)
        .expect("a Vec grows to fit any value encase writes");
    buffer.into_inner()
}

/// A buffer holding `value`, usable in both worlds.
pub fn buffer_of<T: ShaderType + WriteInto>(value: &T) -> ShaderBuffer {
    ShaderBuffer::new(encoded(value), RenderAssetUsages::default())
}

/// Puts `value` in `buffer`. The buffer's size becomes the value's.
pub fn set<T: ShaderType + WriteInto>(buffer: &mut ShaderBuffer, value: &T) {
    let _ = replace_bytes(buffer, encoded(value));
}

/// Puts `bytes` in `buffer`. The buffer's size becomes their length. The
/// bytes it held before come back, so their allocation can be used again.
pub fn replace_bytes(buffer: &mut ShaderBuffer, bytes: Vec<u8>) -> Option<Vec<u8>> {
    let buffer_size = bytes.len() as u64;
    let old = std::mem::replace(
        &mut buffer.data,
        ShaderBufferData::Initialized {
            data: AlignedVec::from(bytes),
            buffer_size,
        },
    );
    match old {
        ShaderBufferData::Initialized { data, .. } if data.alignment() == 1 => {
            Some(data.into_vec())
        }
        ShaderBufferData::Initialized { data, .. } => Some(data.as_slice().to_vec()),
        ShaderBufferData::Uninitialized(_) => None,
    }
}

/// Puts `bytes` at the start of `buffer`, which keeps its size. What lies
/// after them is not sent again, so no shader may read it until it is.
pub fn set_start(buffer: &mut ShaderBuffer, bytes: Vec<u8>) {
    buffer.data = ShaderBufferData::Initialized {
        buffer_size: buffer.buffer_size(),
        data: AlignedVec::from(bytes),
    };
}

/// The bytes `buffer` holds on the CPU, if any.
pub fn bytes(buffer: &ShaderBuffer) -> Option<&[u8]> {
    match &buffer.data {
        ShaderBufferData::Initialized { data, .. } => Some(data.as_slice()),
        ShaderBufferData::Uninitialized(_) => None,
    }
}
