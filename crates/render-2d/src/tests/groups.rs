//! Scene groups: painter order, visibility, offsets, clips, hit regions, limits and the point domain (milestone 8, slice 4).
//!
//! A quad's identity in these tests is its width (`1 + id`), which a group's offset and clip never change.

use std::sync::Arc;

use ck_resources::{
    CpuPixels, HandleError, Mode, ResourceLimits, ResourceService, ResourceState, TextureRef,
    TokenKind,
};
use ck_window::PointerPosition;

use super::support::{RecordingSink, desc, pixels};
use crate::scene::EditScene;
use crate::{
    Filter, FrameQuad, GroupError, GroupKey, HitError, Metrics, POINT_DOMAIN, PointRect, QuadError,
    QuadKey, QuadSink, SceneBridge, SceneLimits, SceneLimitsError, SceneWriter,
};

fn service() -> ResourceService {
    ResourceService::new(ResourceLimits::DEFAULT, Mode::Headless).expect("headless resources")
}

fn texture(service: &ResourceService) -> TextureRef<ResourceState> {
    let reservation = service.reserve_pixels(1, 1).expect("one pixel reservation");
    let pixels = CpuPixels::premultiplied(reservation, vec![0; 4]).expect("RGBA8 length");
    let key = service
        .create_from_pixels(pixels)
        .unwrap_or_else(|_| panic!("texture admitted"));
    service.retain(key).expect("public texture remains live")
}

/// A bridge attached to a recording sink (a 100 by 80 point window at 2 pixels per point) and its one writer.
struct Rig {
    bridge: Arc<SceneBridge>,
    writer: SceneWriter,
    sink: Arc<RecordingSink>,
    texture: TextureRef<ResourceState>,
    _service: ResourceService,
}

impl Rig {
    fn new() -> Self {
        Self::with(SceneLimits::DEFAULT)
    }

    fn with(limits: SceneLimits) -> Self {
        let service = service();
        let texture = texture(&service);
        let bridge = SceneBridge::with_limits(Filter::Nearest, limits).expect("valid limits");
        let sink = RecordingSink::new();
        let attached: Arc<dyn QuadSink> = Arc::clone(&sink) as Arc<dyn QuadSink>;
        bridge
            .attach(&desc(100, 80), pixels(200, 160), attached)
            .expect("first attach");
        let writer = bridge.take_writer().expect("the one writer");
        Self {
            bridge,
            writer,
            sink,
            texture,
            _service: service,
        }
    }

    /// A quad with identity `id` (its width is `1 + id`) in `group`, at (0, 0).
    fn quad(&mut self, group: Option<GroupKey>, id: u32) -> QuadKey {
        self.quad_at(group, id, 0.0, 0.0)
    }

    fn quad_at(&mut self, group: Option<GroupKey>, id: u32, x: f64, y: f64) -> QuadKey {
        self.writer
            .create_quad_in(group, self.texture.clone(), x, y, f64::from(1 + id), 1.0)
            .expect("a quad")
    }

    /// Publishes and returns the frame's quads.
    fn frame(&mut self) -> Vec<FrameQuad> {
        assert!(self.writer.publish(), "the scene changed");
        self.sink
            .last()
            .expect("a snapshot")
            .scene
            .expect("a frame")
            .quads()
            .to_vec()
    }

    /// The identities of the frame's quads, bottom first.
    fn order(&mut self) -> Vec<u32> {
        self.frame().iter().map(identity).collect()
    }
}

fn identity(quad: &FrameQuad) -> u32 {
    let width = quad.width;
    assert!(width >= 1.0 && width.fract() == 0.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small whole number"
    )]
    {
        width as u32 - 1
    }
}

fn position(x: f64, y: f64) -> PointerPosition {
    PointerPosition::from_points(x, y).expect("a position")
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> PointRect {
    PointRect::new(x, y, width, height)
}

fn metrics(scale: u32) -> Metrics {
    Metrics {
        points_width: 100,
        points_height: 80,
        pixels: pixels(100 * scale, 80 * scale),
        ui_scale_k: None,
    }
}

fn hit_keys_at(rig: &Rig, x: f64, y: f64) -> Option<String> {
    rig.bridge
        .hit_regions()
        .expect("published regions")
        .key_at(position(x, y))
        .map(str::to_owned)
}

mod bounds_and_readback;
mod hits_and_tags;
mod order_and_clips;
