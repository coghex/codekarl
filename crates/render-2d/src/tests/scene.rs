//! Ordered persistent scenes, immutable publications and retained texture pins.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use ck_resources::{
    CpuPixels, HandleError, Mode, ResourceLimits, ResourceService, ResourceState, ServiceWakes,
    TextureKey, TextureRef, TokenKind,
};

use super::support::{LatestSink, RecordingSink, desc, image, pixels};
use crate::{
    Filter, Metrics, Phase, Quad, QuadError, QuadKey, QuadSink, SceneBridge, SceneLimits,
    SceneLimitsError, Snapshot, SourceRect,
};

fn service() -> ResourceService {
    ResourceService::new(ResourceLimits::DEFAULT, Mode::Headless).expect("headless resources")
}

fn texture(service: &ResourceService) -> (TextureKey, TextureRef<ResourceState>) {
    let reservation = service.reserve_pixels(1, 1).expect("one pixel reservation");
    let pixels = CpuPixels::premultiplied(reservation, vec![0; 4]).expect("RGBA8 length");
    let key = service
        .create_from_pixels(pixels)
        .unwrap_or_else(|_| panic!("texture admitted"));
    let retained = service.retain(key).expect("public texture remains live");
    (key, retained)
}

fn attach(bridge: &SceneBridge, sink: &Arc<RecordingSink>) {
    let sink: Arc<dyn QuadSink> = Arc::clone(sink) as Arc<dyn QuadSink>;
    bridge
        .attach(&desc(100, 80), pixels(200, 160), sink)
        .expect("first attach");
}

fn latest_snapshot(sink: &RecordingSink) -> Snapshot {
    sink.last().expect("snapshot published")
}

mod frames_and_placement;
mod tokens_and_edits;
