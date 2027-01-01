//! Scene groups read back on a backend (milestone 8, slice 4): the scenes, the instances a real group scene places to, the CPU
//! reference and the checks, shared by the Metal and the Vulkan readback targets and by the library's own windowless test of this very
//! logic (where the "backend" is the CPU reference).
//!
//! Each scene is built through the public writer (`create_group`, `raise_group`, `set_group_visible`, `set_group_offset`,
//! `set_group_clip`, `raise_groups`) over a real resource service and a real bridge. Every published frame is placed with
//! [`FrameQuad::place`](ck_render_2d::FrameQuad::place) at the window's metrics (40 by 30 points at 2 pixels per point, an 80 by
//! 60 pixel target), and the placed quads, in painter order, are the instances a backend draws. The checks compare a backend's pixels
//! with the CPU reference **exactly**, and then pin what each frame means: which group shows on top, what a hidden group draws,
//! where an offset moves a quad, and where a clip cuts, with the texels trimmed rather than squashed.
//!
//! The includer declares `mod api` re-exporting `ck-render-2d`'s public items (`pub use ck_render_2d::*;` in an integration
//! target, `pub use crate::*;` in the library's tests).

mod reference;
mod theme;

use std::sync::{Arc, Mutex, PoisonError};

use ck_resources::{
    CpuPixels, Mode, ResourceLimits, ResourceService, ResourceState, TextureKey, TextureRef,
};
use ck_window::{PixelSize, WindowDesc};

use super::api::{Filter, Metrics, PointRect, QuadSink, SceneBridge, SceneWriter, Snapshot, Tint};

pub(crate) use reference::check;
use theme::{GLYPH, WHITE, place_window, theme_pictures};

/// What draws one frame: the pictures, the target's size and the frame's instances in, the target's RGBA8 pixels out.
pub(crate) type Draw<'a> = dyn FnMut(&[Picture], (u32, u32), &[Instance]) -> Vec<u8> + 'a;

/// The reference: the clear, then each instance in painter order, nearest sampled at the target pixel's centre, tinted and composited
/// source-over (the pictures' texels are opaque or clear, so that is a replacement or nothing).
#[must_use]
pub(crate) fn reference(pictures: &[Picture], size: (u32, u32), instances: &[Instance]) -> Vec<u8> {
    reference::render(pictures, size, instances)
}

/// The clear colour (the same as the other scene readbacks').
pub(crate) const CLEAR: [f32; 3] = [0.1, 0.2, 0.3];

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
/// The theme's place-window colours (`assets/ui/theme.toml`): the near-black body, the cyan outline and title bar, the amber divider.
const BODY: [u8; 4] = [0x15, 0x11, 0x0a, 255];
const CYAN: [u8; 4] = [0x4f, 0xb3, 0xc8, 255];
const AMBER: [u8; 4] = [0xc9, 0x93, 0x2e, 255];

/// The clear colour as the byte pixel a target holds.
#[must_use]
pub(crate) fn clear_pixel() -> [u8; 4] {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a fraction from 0 to 1 scaled to 0..=255 and rounded"
    )]
    let byte = |channel: f32| (channel * 255.0).round() as u8;
    [byte(CLEAR[0]), byte(CLEAR[1]), byte(CLEAR[2]), 255]
}

/// An RGBA8 image.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes: Vec<u8>,
}

/// One placed quad: the image it shows, its destination in pixels and the visible part of the image as fractions.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Instance {
    pub(crate) image: usize,
    pub(crate) destination: [i32; 4],
    pub(crate) source: [f32; 4],
    /// The quad's premultiplied RGBA8 tint (`[255; 4]` for none).
    pub(crate) tint: [u8; 4],
}

/// What the frame means, in the checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
    /// Red below, green above, overlapping.
    GreenOnTop,
    /// The lower group raised: red above green.
    RedOnTop,
    /// The upper (green) group hidden.
    GreenHidden,
    /// Green hidden and the red group moved by (6, 4) points.
    RedMoved,
    /// The chrome and content pair, edited in one callback.
    ChromeAndContent,
    /// A scroll list's rows group scrolled by two whole rows.
    ListScrolledTwoRows,
    /// A scroll list's rows group scrolled by half a row.
    ListScrolledHalfRow,
    /// A place window's frame (a 40 by 30 UI pixel body, title bar and divider), one UI pixel `scale` points.
    PlaceWindow { scale: u32 },
    /// One line of white glyphs tinted near-black over a cyan bar.
    TintedGlyphs,
}

/// One published frame.
pub(crate) struct Frame {
    pub(crate) meaning: Meaning,
    /// The target's size in pixels.
    pub(crate) size: (u32, u32),
    pub(crate) instances: Vec<Instance>,
}

pub(crate) struct Scenes {
    pub(crate) pictures: Vec<Picture>,
    pub(crate) frames: Vec<Frame>,
}

fn solid(colour: [u8; 4]) -> Picture {
    Picture {
        width: 1,
        height: 1,
        bytes: colour.to_vec(),
    }
}

/// Four texels in a column: red, green, blue, yellow (a list row, with quarters that show how it was cut).
fn bands() -> Picture {
    Picture {
        width: 1,
        height: 4,
        bytes: [RED, GREEN, BLUE, YELLOW].concat(),
    }
}

/// Four texels in a row: yellow, green, blue, magenta.
fn strip() -> Picture {
    Picture {
        width: 4,
        height: 1,
        bytes: [YELLOW, GREEN, BLUE, MAGENTA].concat(),
    }
}

fn texture(
    service: &ResourceService,
    picture: &Picture,
) -> (TextureKey, TextureRef<ResourceState>) {
    let reservation = service
        .reserve_pixels(picture.width, picture.height)
        .expect("a pixel reservation");
    let pixels =
        CpuPixels::premultiplied(reservation, picture.bytes.clone()).expect("RGBA8 length");
    let key = service
        .create_from_pixels(pixels)
        .unwrap_or_else(|_| panic!("texture admitted"));
    (key, service.retain(key).expect("the texture is live"))
}

/// A sink that keeps the last snapshot.
#[derive(Default)]
struct Last(Mutex<Option<Snapshot>>);

impl QuadSink for Last {
    fn publish(&self, snapshot: Snapshot) -> Option<Snapshot> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(snapshot);
        None
    }
}

/// A bridge attached to a recording sink, `points` points across at 2 pixels per point, and its writer.
fn scene(points: (u32, u32)) -> (Arc<SceneBridge>, Arc<Last>, SceneWriter) {
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = Arc::new(Last::default());
    let attached: Arc<dyn QuadSink> = Arc::clone(&sink) as Arc<dyn QuadSink>;
    bridge
        .attach(
            &WindowDesc {
                title: "groups".to_owned(),
                width: points.0,
                height: points.1,
                clear: CLEAR,
                ..WindowDesc::default()
            },
            PixelSize {
                width: points.0 * 2,
                height: points.1 * 2,
            },
            attached,
        )
        .expect("attached");
    let writer = bridge.take_writer().expect("the one writer");
    (bridge, sink, writer)
}

/// Publishes the writer's edits (one frame, which the call asserts) and returns the instances the frame places to, in painter order.
fn publish(writer: &mut SceneWriter, sink: &Last, keys: &[TextureKey], meaning: Meaning) -> Frame {
    assert!(writer.publish(), "{meaning:?}: the edits made one frame");
    let snapshot = sink
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .expect("a published snapshot");
    let metrics: Metrics = snapshot.metrics;
    let frame = snapshot.scene.expect("a scene frame");
    let instances = frame
        .quads()
        .iter()
        .filter_map(|quad| {
            let placed = quad.place(&metrics)?;
            let image = keys
                .iter()
                .position(|key| *key == placed.texture.key())
                .expect("a known texture");
            Some(Instance {
                image,
                destination: [
                    placed.destination.left,
                    placed.destination.top,
                    placed.destination.right,
                    placed.destination.bottom,
                ],
                source: [
                    placed.source.left,
                    placed.source.top,
                    placed.source.right,
                    placed.source.bottom,
                ],
                tint: quad.tint.rgba(),
            })
        })
        .collect();
    Frame {
        meaning,
        size: (metrics.pixels.width, metrics.pixels.height),
        instances,
    }
}

/// The scenes: the groups' three scenes, the list's, the place window at two scales and the tinted glyphs.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "the scenes are built in the order the frames are described, each with its writer calls beside the frame it publishes"
)]
pub(crate) fn scenes() -> Scenes {
    let service =
        ResourceService::new(ResourceLimits::DEFAULT, Mode::Headless).expect("headless resources");
    let mut pictures = vec![solid(RED), solid(GREEN), strip(), bands()];
    pictures.extend(theme_pictures());
    let textures: Vec<(TextureKey, TextureRef<ResourceState>)> = pictures
        .iter()
        .map(|picture| texture(&service, picture))
        .collect();
    let keys: Vec<TextureKey> = textures.iter().map(|(key, _)| *key).collect();
    let mut frames = Vec::new();

    // Scene 1: a red quad in a group, a green quad in a later group, overlapping.
    let (_bridge, sink, mut writer) = scene((40, 30));
    let low = writer.create_group().expect("a group");
    let high = writer.create_group().expect("a group");
    writer
        .create_quad_in(Some(low), textures[0].1.clone(), 0.0, 0.0, 20.0, 20.0)
        .expect("the red quad");
    writer
        .create_quad_in(Some(high), textures[1].1.clone(), 10.0, 10.0, 20.0, 20.0)
        .expect("the green quad");
    frames.push(publish(&mut writer, &sink, &keys, Meaning::GreenOnTop));
    writer.raise_group(low).expect("raised");
    frames.push(publish(&mut writer, &sink, &keys, Meaning::RedOnTop));
    writer.set_group_visible(high, false).expect("hidden");
    frames.push(publish(&mut writer, &sink, &keys, Meaning::GreenHidden));
    writer.set_group_offset(low, 6.0, 4.0).expect("moved");
    frames.push(publish(&mut writer, &sink, &keys, Meaning::RedMoved));

    // Scene 2: the chrome and the content, edited in one callback and published once.
    let (_bridge, sink, mut writer) = scene((40, 30));
    let content = writer.create_group().expect("a group");
    let chrome = writer.create_group().expect("a group");
    writer
        .create_quad_in(Some(content), textures[2].1.clone(), 0.0, 0.0, 32.0, 8.0)
        .expect("the strip");
    writer
        .create_quad_in(Some(chrome), textures[0].1.clone(), 0.0, 0.0, 40.0, 6.0)
        .expect("the chrome bar");
    writer.set_group_offset(chrome, 0.0, 2.0).expect("moved");
    writer.set_group_offset(content, 4.0, 10.0).expect("moved");
    writer
        .set_group_clip(content, Some(PointRect::new(12.0, 10.0, 16.0, 8.0)))
        .expect("clipped");
    writer.raise_groups(&[content, chrome]).expect("raised");
    frames.push(publish(
        &mut writer,
        &sink,
        &keys,
        Meaning::ChromeAndContent,
    ));

    // Scene 3: a scroll list's rows group, as `list.lua` builds it. 20 rows 10 points high (a row is a `bands` quad: four colour
    // quarters), 5 in view in a list at (5, 5), 40 wide and 50 high, in a 50 by 60 point window. The rows group's offset is
    // `(5, 5 - s)` and its clip the list's visible rectangle (5, 5, 40, 50); only the rows that intersect it have quads.
    let (_bridge, sink, mut writer) = scene((50, 60));
    let rows = writer.create_group().expect("a group");
    writer
        .set_group_clip(rows, Some(PointRect::new(5.0, 5.0, 40.0, 50.0)))
        .expect("clipped");
    let mut quads = std::collections::BTreeMap::new();
    for (scroll, meaning) in [
        (20.0_f64, Meaning::ListScrolledTwoRows),
        (5.0_f64, Meaning::ListScrolledHalfRow),
    ] {
        // The rows that intersect the visible rectangle at this scroll, each created if it is not there, the others destroyed.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "row indices are small and non-negative"
        )]
        let (first, last) = (
            (scroll / 10.0).floor() as u32 + 1,
            (((scroll + 50.0) / 10.0).ceil() as u32).min(20),
        );
        let stale: Vec<u32> = quads
            .keys()
            .copied()
            .filter(|row| *row < first || *row > last)
            .collect();
        for row in stale {
            if let Some(quad) = quads.remove(&row) {
                writer.destroy_quad(quad).expect("destroyed");
            }
        }
        for row in first..=last {
            quads.entry(row).or_insert_with(|| {
                writer
                    .create_quad_in(
                        Some(rows),
                        textures[3].1.clone(),
                        0.0,
                        f64::from(row - 1) * 10.0,
                        40.0,
                        10.0,
                    )
                    .expect("a row")
            });
        }
        writer
            .set_group_offset(rows, 5.0, 5.0 - scroll)
            .expect("scrolled");
        frames.push(publish(&mut writer, &sink, &keys, meaning));
    }

    // Scenes 4 and 5: a place window's frame at one point and two points per UI pixel; scene 6: tinted glyphs over a cyan bar.
    for scale in [1_u32, 2] {
        let (_bridge, sink, mut writer) = scene((40 * scale, 30 * scale));
        place_window(&mut writer, &textures, scale);
        frames.push(publish(
            &mut writer,
            &sink,
            &keys,
            Meaning::PlaceWindow { scale },
        ));
    }
    let (_bridge, sink, mut writer) = scene((20, 20));
    let bar = writer
        .create_quad(textures[WHITE].1.clone(), 0.0, 0.0, 20.0, 20.0)
        .expect("the bar");
    writer
        .set_tint(bar, Tint::premultiplied(CYAN))
        .expect("tinted");
    let glyph = writer
        .create_quad(textures[GLYPH].1.clone(), 2.0, 2.0, 10.0, 14.0)
        .expect("the glyph");
    writer
        .set_tint(glyph, Tint::premultiplied(BODY))
        .expect("tinted");
    frames.push(publish(&mut writer, &sink, &keys, Meaning::TintedGlyphs));

    Scenes { pictures, frames }
}
