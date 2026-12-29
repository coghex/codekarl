//! Synchronous off-screen Metal readback helpers used by the pixel tests.

use std::collections::HashMap;
use std::ffi::{c_char, c_void};

use crate::batch::{
    CompatDecision, FrameCounters, INSTANCE_STRIDE, InstanceRecord, Layout, Resolved,
    build_scene_in,
};
use crate::frame::{InstanceRole, MetalInstance, MetalSceneSource};
use crate::quad::{DestinationRect, MetalFilter, MetalQuad};
use crate::scene::{CHECKER_SIDE, checker_pixels};
use crate::{Error, message};

use super::QUAD_LIBRARY;
use super::ffi::{
    NativeQuad, NativeReadbackImage, ck_pr_readback, ck_pr_readback_quad, ck_pr_readback_scene,
};

/// Renders the same clear into an off-screen `width` x `height` BGRA8 texture and reads its pixels back,
/// synchronously, on the calling thread. It shares the presenter's clear-encoding code and is used by
/// the readback test and by nothing else.
///
/// # Errors
///
/// The native layer's message when there is no device or the work fails.
pub fn readback_clear(width: u32, height: u32, rgb: [f32; 3]) -> Result<Vec<u8>, Error> {
    let length = (width as usize) * (height as usize) * 4;
    let mut pixels = vec![0_u8; length];
    let mut error = [0_u8; 512];
    // SAFETY: `rgb`, `pixels` (of the stated length) and `error` are valid for the synchronous call.
    let status = unsafe {
        ck_pr_readback(
            width,
            height,
            rgb.as_ptr(),
            pixels.as_mut_ptr(),
            pixels.len(),
            error.as_mut_ptr().cast::<c_char>(),
            error.len(),
        )
    };
    if status == 0 {
        Ok(pixels)
    } else {
        Err(message(&error))
    }
}

/// [`readback_clear`] with a quad drawn over the clear, by the presenter's own encoding code, pipeline and
/// samplers (so the pixel tests check exactly what the presenter draws). `quad` `None` is the clear alone.
/// Used by the readback tests and by nothing else.
///
/// # Errors
///
/// The native layer's message when there is no device or the work fails.
pub fn readback_quad(
    width: u32,
    height: u32,
    rgb: [f32; 3],
    quad: Option<&MetalQuad>,
) -> Result<Vec<u8>, Error> {
    let length = (width as usize) * (height as usize) * 4;
    let mut pixels = vec![0_u8; length];
    let mut error = [0_u8; 512];
    let native = quad.map_or(NativeQuad::NONE, NativeQuad::of);
    let image = quad.map_or(&[][..], |quad| quad.pixels().pixels());
    // SAFETY: `rgb`, the library bytes, `native`, `image`, `pixels` (of the stated length) and `error` are
    // valid for the synchronous call.
    let status = unsafe {
        ck_pr_readback_quad(
            width,
            height,
            rgb.as_ptr(),
            QUAD_LIBRARY.as_ptr(),
            QUAD_LIBRARY.len(),
            &raw const native,
            image.as_ptr(),
            image.len(),
            pixels.as_mut_ptr(),
            pixels.len(),
            error.as_mut_ptr().cast::<c_char>(),
            error.len(),
        )
    };
    if status == 0 {
        Ok(pixels)
    } else {
        Err(message(&error))
    }
}

/// A texture of an off-screen scene ([`readback_scene`]): `width` x `height` premultiplied RGBA8 pixels, rows top first.
#[derive(Debug, Clone, Copy)]
pub struct ReadbackImage<'a> {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// Exactly `width x height x 4` bytes.
    pub pixels: &'a [u8],
}

/// Which texture an off-screen instance shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadbackTexture {
    /// The checker, as for a key with nothing shown yet (always sampled nearest, over the instance's whole destination).
    Checker,
    /// The image at this index of the images given.
    Image(usize),
}

/// One instance of an off-screen scene ([`readback_scene`]); validated like the presenter validates a source's instances.
#[derive(Debug, Clone, Copy)]
pub struct ReadbackInstance {
    /// The texture it shows.
    pub texture: ReadbackTexture,
    /// The destination in whole pixels.
    pub destination: DestinationRect,
    /// The visible part of the texture as fractions of it, `[left, top, right, bottom]`.
    pub source: [f32; 4],
    /// Premultiplied RGBA8 tint multiplier.
    pub tint: [u8; 4],
}

/// Which path an off-screen scene is drawn through ([`readback_scene_counted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadbackPath {
    /// CK-116's per-texture batches (the hidden ordinary option M5-10b measures its baseline with).
    Ordinary,
    /// The bindless path: a table of `texture_slots` entries (slot 0 the checker, then the images given, the rest the checker),
    /// one run of instances selecting their image by slot, split only into draws of at most `chunk` instances.
    Bindless {
        /// The entry count of the table (at least one more than the images given).
        texture_slots: u32,
        /// The most instances one draw takes.
        chunk: u32,
        /// The `n`-th drawn instance has its slot forced out of the table: skipped and counted, never read by the GPU.
        force_out_of_range_at: Option<usize>,
    },
}

/// Renders the clear, an optional legacy quad and a scene's instances off screen and reads the pixels back, through the
/// presenter's own instance layout, batching, pipeline, samplers and encoding (so the pixel tests check exactly what the
/// presenter draws). `filter` samples every image batch; the checker is always nearest. Used by the readback tests and by
/// nothing else. This is the ordinary path; [`readback_scene_counted`] chooses the path and returns the frame's counters.
///
/// # Errors
///
/// An instance naming an image that was not given, a malformed image, or the native layer's message when there is no
/// device or the work fails.
pub fn readback_scene(
    width: u32,
    height: u32,
    rgb: [f32; 3],
    quad: Option<&MetalQuad>,
    filter: MetalFilter,
    images: &[ReadbackImage<'_>],
    instances: &[ReadbackInstance],
) -> Result<Vec<u8>, Error> {
    readback_scene_counted(
        width,
        height,
        rgb,
        quad,
        filter,
        images,
        instances,
        ReadbackPath::Ordinary,
    )
    .map(|(pixels, _)| pixels)
}

/// [`readback_scene`] through `path`, returning the pixels and what building the frame counted (draws, slots skipped, pins).
///
/// # Errors
///
/// As [`readback_scene`], and a bindless table smaller than the images given plus the checker.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the size, the clear colour, the quad, the filter, the images, the instances and the path the readback names, and the one native call that draws them"
)]
pub fn readback_scene_counted(
    width: u32,
    height: u32,
    rgb: [f32; 3],
    quad: Option<&MetalQuad>,
    filter: MetalFilter,
    images: &[ReadbackImage<'_>],
    instances: &[ReadbackInstance],
    path: ReadbackPath,
) -> Result<(Vec<u8>, FrameCounters), Error> {
    struct Listed<'a>(&'a [ReadbackInstance]);

    impl MetalSceneSource<usize> for Listed<'_> {
        fn place(&self, _width: u32, _height: u32, out: &mut dyn FnMut(MetalInstance<usize>)) {
            for instance in self.0 {
                out(MetalInstance {
                    key: match instance.texture {
                        ReadbackTexture::Checker => usize::MAX,
                        ReadbackTexture::Image(index) => index,
                    },
                    destination: instance.destination,
                    source: instance.source,
                    tint: instance.tint,
                    role: InstanceRole::Scene,
                });
            }
        }
    }

    if let Some(bad) = instances.iter().find(|instance| {
        matches!(instance.texture, ReadbackTexture::Image(index) if index >= images.len())
    }) {
        return Err(Error(format!(
            "an instance names the image {:?}, but {} were given",
            bad.texture,
            images.len()
        )));
    }
    let length = (width as usize) * (height as usize) * 4;
    let mut pixels = vec![0_u8; length];
    let mut error = [0_u8; 512];
    let native = quad.map_or(NativeQuad::NONE, NativeQuad::of);
    let quad_image = quad.map_or(&[][..], |quad| quad.pixels().pixels());
    let natives: Vec<NativeReadbackImage> = images
        .iter()
        .map(|image| NativeReadbackImage {
            pixels: image.pixels.as_ptr(),
            length: image.pixels.len(),
            width: image.width,
            height: image.height,
        })
        .collect();
    let checker = checker_pixels();
    let native_checker = NativeReadbackImage {
        pixels: checker.as_ptr(),
        length: checker.len(),
        width: CHECKER_SIDE,
        height: CHECKER_SIDE,
    };
    let mut records = vec![
        InstanceRecord {
            destination: [0.0; 4],
            source: [0.0; 4],
            slot: 0,
            tint: [255; 4],
            padding: [0; 2],
        };
        instances.len()
    ];
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let capacity = records.len();
    let (layout, table_slots) = match path {
        ReadbackPath::Ordinary => (Layout::Ordinary, 0),
        ReadbackPath::Bindless {
            texture_slots,
            chunk,
            force_out_of_range_at,
        } => {
            if usize::try_from(texture_slots).unwrap_or(usize::MAX) <= images.len() {
                return Err(Error(format!(
                    "the table of {texture_slots} slots cannot hold the checker and {} images",
                    images.len()
                )));
            }
            (
                Layout::Bindless {
                    texture_slots,
                    chunk,
                    force_out_of_range_at,
                },
                texture_slots,
            )
        }
    };
    let counters = build_scene_in(
        layout,
        &Listed(instances),
        (width, height),
        capacity,
        &mut |slot, record| records[slot] = record,
        // The ordinary handle is 1 + the image's index (the native readback maps it to the texture it makes); the bindless
        // slot is the same number (slot 0 the checker), the handle null.
        &mut |key| {
            (key != usize::MAX).then(|| Resolved {
                handle: if matches!(path, ReadbackPath::Ordinary) {
                    (key + 1) as *mut c_void
                } else {
                    std::ptr::null_mut()
                },
                slot: u32::try_from(key + 1).unwrap_or(u32::MAX),
            })
        },
        // Every instance of an off-screen scene has the scene role: there is no compatibility quad to decide.
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    )
    .counters;
    let drawn_bytes = usize::try_from(counters.instances).unwrap_or(0) * INSTANCE_STRIDE;
    // SAFETY: every pointer (`rgb`, the library, `native`, the images and the checker with their pixels, the records and
    // the batches) is valid for the synchronous call, and the lengths are those of the slices they come from.
    let status = unsafe {
        ck_pr_readback_scene(
            width,
            height,
            rgb.as_ptr(),
            QUAD_LIBRARY.as_ptr(),
            QUAD_LIBRARY.len(),
            &raw const native,
            quad_image.as_ptr(),
            quad_image.len(),
            natives.as_ptr(),
            natives.len(),
            &raw const native_checker,
            records.as_ptr().cast::<c_void>(),
            drawn_bytes,
            batches.as_ptr(),
            u32::try_from(batches.len()).unwrap_or(u32::MAX),
            i32::from(filter == MetalFilter::Linear),
            table_slots,
            pixels.as_mut_ptr(),
            pixels.len(),
            error.as_mut_ptr().cast::<c_char>(),
            error.len(),
        )
    };
    if status == 0 {
        Ok((pixels, counters))
    } else {
        Err(message(&error))
    }
}
