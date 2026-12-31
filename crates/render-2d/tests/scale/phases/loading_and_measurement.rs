//! Texture loading, full-scene setup, and measurement window helpers for Metal scale phases.

use std::time::{Duration, Instant};

use ck_render_2d::{MetricsWindow, QuadKey, now_ns};
use ck_resources::{AdmitError, ResourceService, StatusState, TextureKey};

use crate::evidence::{self, SAMPLE_NS, WARM_UP_NS};
use crate::json::J;
use crate::layout;
use crate::rig::{Cadence, PERIOD_NS, Scene};

use super::{Foreground, READ_WITHIN, READY_BOUND, Units};

// ---------------------------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------------------------

/// What a load run measured by the service's and the presenter's own clocks.
pub(super) struct Loaded {
    pub(super) keys: Vec<TextureKey>,
    /// The clock just before the first `load`.
    pub(super) first_load_ns: u64,
    /// The presenter's first and last adoption boundary after it.
    first_ready_ns: u64,
    pub(super) last_ready_ns: u64,
    /// Loads the service refused, by reason.
    pub(super) refused: Vec<(String, u64)>,
}

pub(super) fn count(refused: &mut Vec<(String, u64)>, reason: String) {
    match refused.iter_mut().find(|(name, _)| *name == reason) {
        Some((_, n)) => *n += 1,
        None => refused.push((reason, 1)),
    }
}

/// A short name for the reason of an admission refusal.
pub(super) fn reason(error: &AdmitError) -> String {
    match error {
        AdmitError::RegistryFull => "texture count (registry full)".to_owned(),
        AdmitError::JobsFull => "job slots".to_owned(),
        AdmitError::Capacity { budget, .. } => format!("budget {budget:?}"),
        other => format!("{other:?}"),
    }
}

/// Loads `names` at `per_update` creations per tick of a 60 Hz schedule (the foreground moving) and waits until every admitted one is
/// ready or `READY_BOUND` passes. A refusal is counted, not an error (the caps phase expects some).
pub(super) fn load_all(
    scene: &mut Scene,
    names: &[String],
    per_update: usize,
    foreground: &mut Foreground,
    expect_all: bool,
) -> Result<Loaded, String> {
    let mut cadence = Cadence::starting_at(now_ns());
    let before = scene.stats().map_or(0, |stats| stats.textures_ready);
    let first_load_ns = now_ns();
    let mut keys = Vec::with_capacity(names.len());
    let mut refused = Vec::new();
    let mut next = 0;
    let limit = Instant::now() + READY_BOUND;
    loop {
        if let Some(message) = scene.failure() {
            return Err(format!("the presenter failed while loading: {message}"));
        }
        let end = (next + per_update).min(names.len());
        for name in &names[next..end] {
            match scene.service.load(name) {
                Ok(key) => keys.push(key),
                Err(error) => count(&mut refused, reason(&error)),
            }
        }
        next = end;
        foreground.tick(scene);
        cadence.tick();
        if next == names.len() {
            let (ready, failed) = ready_and_failed(&scene.service, &keys);
            if failed != 0 {
                return Err(format!("{failed} of the loaded textures failed"));
            }
            if ready == keys.len() {
                break;
            }
        }
        if Instant::now() >= limit {
            let (ready, _) = ready_and_failed(&scene.service, &keys);
            return Err(format!(
                "only {ready} of {} textures were ready after {READY_BOUND:?}",
                keys.len()
            ));
        }
    }
    if expect_all && keys.len() != names.len() {
        return Err(format!(
            "{} of {} loads were refused: {refused:?}",
            names.len() - keys.len(),
            names.len()
        ));
    }
    let stats = scene
        .stats()
        .ok_or("the presenter gave no stats after the load")?;
    if stats.textures_ready < before + keys.len() as u64 {
        return Err(format!(
            "the presenter adopted {} revisions for {} loads",
            stats.textures_ready - before,
            keys.len()
        ));
    }
    Ok(Loaded {
        keys,
        first_load_ns,
        first_ready_ns: stats.first_ready_ns,
        last_ready_ns: stats.last_ready_ns,
        refused,
    })
}

/// The number of `keys` that are ready and the number that failed.
pub(super) fn ready_and_failed(service: &ResourceService, keys: &[TextureKey]) -> (usize, usize) {
    let (mut ready, mut failed) = (0, 0);
    for key in keys {
        match service.status(*key).map(|status| status.state) {
            Ok(StatusState::Ready) => ready += 1,
            Ok(StatusState::Failed) => failed += 1,
            _ => {}
        }
    }
    (ready, failed)
}

/// Texture names of set A, `0 .. count`.
pub(super) fn set_a(count: u32) -> Vec<String> {
    (0..count).map(layout::set_a_name).collect()
}

/// A record of a load run: the service's and the presenter's own timestamps and the rate between them.
pub(super) fn load_record(loaded: &Loaded, label: &str) -> J {
    let span_ns = loaded.last_ready_ns.saturating_sub(loaded.first_load_ns);
    #[expect(
        clippy::cast_precision_loss,
        reason = "counts and spans far below 2^53 become a rate"
    )]
    let rate = if span_ns == 0 {
        0.0
    } else {
        loaded.keys.len() as f64 / (span_ns as f64 / 1e9)
    };
    J::o([
        ("label", J::s(label)),
        ("loaded", J::U(loaded.keys.len() as u64)),
        ("first_load_ns", J::U(loaded.first_load_ns)),
        ("first_ready_ns", J::U(loaded.first_ready_ns)),
        ("last_ready_ns", J::U(loaded.last_ready_ns)),
        ("first_load_to_last_ready_ns", J::U(span_ns)),
        ("loads_per_second", J::F(rate)),
        (
            "refused",
            J::A(
                loaded
                    .refused
                    .iter()
                    .map(|(reason, n)| {
                        J::o([("reason", J::s(reason.clone())), ("count", J::U(*n))])
                    })
                    .collect(),
            ),
        ),
    ])
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

/// The full scene: 65,536 quads over `keys` (set A in order), created and published once.
pub(super) fn build_full_scene(
    scene: &mut Scene,
    keys: &[TextureKey],
    units: Units,
) -> Result<Vec<QuadKey>, String> {
    let mut quads = Vec::with_capacity(layout::SCENE_QUADS as usize);
    for index in 0..layout::SCENE_QUADS {
        let placed = layout::scene_quad(index, true);
        let reference = scene
            .service
            .retain(keys[placed.texture as usize])
            .map_err(|error| format!("quad {index}: {error:?}"))?;
        quads.push(
            scene
                .writer
                .create_quad(
                    reference,
                    units.point(placed.x),
                    units.point(placed.y),
                    units.point(placed.width),
                    units.point(placed.height),
                )
                .map_err(|error| format!("quad {index}: {error:?}"))?,
        );
    }
    Ok(quads)
}

/// Waits until the presenter has drawn a frame that has `instances` instances, all resolved to a shown revision (none the checker).
pub(super) fn wait_drawn(scene: &Scene, instances: u64, bound: Duration) -> Result<(), String> {
    let limit = Instant::now() + bound;
    loop {
        if let Some(stats) = scene.stats()
            && stats.last.instances == instances
            && stats.last.resolved == instances
            && stats.last.checker == 0
        {
            return Ok(());
        }
        if let Some(message) = scene.failure() {
            return Err(format!("the presenter failed: {message}"));
        }
        if Instant::now() >= limit {
            return Err(format!(
                "no frame of {instances} resolved instances in {bound:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ---------------------------------------------------------------------------------------------
// Measurement
// ---------------------------------------------------------------------------------------------

/// What a window run produced.
pub(super) struct Measured {
    pub(super) reading: Option<ck_render_2d::MetricsReading>,
    cadence: Cadence,
    adopted_before_start: bool,
    pub(super) republished: u64,
}

/// Opens the common window (`T0 + 5 s` to `+ 30 s`) and runs `work` on every tick of the 60 Hz schedule until the window's end, then
/// reads it.
pub(super) fn measure(
    scene: &mut Scene,
    id: u32,
    mut work: impl FnMut(&mut Scene, u64) -> bool,
) -> Result<Measured, String> {
    let t0 = now_ns();
    let start = t0 + WARM_UP_NS;
    let end = start + SAMPLE_NS;
    scene.request_window(MetricsWindow {
        id,
        start,
        end: Some(end),
    })?;
    let mut cadence = Cadence::starting_at(t0);
    let mut adopted = None;
    let mut republished = 0;
    loop {
        let now = cadence.tick();
        if adopted.is_none() {
            adopted = scene.adopted(id);
        }
        if work(scene, now) {
            republished += 1;
        }
        if now >= end + 3 * PERIOD_NS {
            break;
        }
        if let Some(message) = scene.failure() {
            return Err(format!("the presenter failed during the window: {message}"));
        }
    }
    let adopted_before_start = adopted.is_some_and(|at| at < start);
    let reading = scene.read_window(id, READ_WITHIN);
    Ok(Measured {
        reading,
        cadence,
        adopted_before_start,
        republished,
    })
}

pub(super) fn measured_record(measured: &Measured) -> J {
    J::o([
        (
            "reading",
            measured.reading.as_ref().map_or(J::Null, evidence::reading),
        ),
        (
            "adopted_before_start",
            J::Bool(measured.adopted_before_start),
        ),
        ("republications", J::U(measured.republished)),
        (
            "schedule",
            J::o([
                ("ticks", J::U(measured.cadence.ticks)),
                ("late_ticks", J::U(measured.cadence.late)),
                ("worst_late_ns", J::U(measured.cadence.worst_late_ns)),
                ("period_ns", J::U(PERIOD_NS)),
            ]),
        ),
    ])
}

/// The run's memory and the presenter's charges at the end of a phase.
pub(super) fn memory(scene: &Scene) -> J {
    let mut record = J::o([(
        "phys_footprint_bytes",
        evidence::footprint_bytes().map_or(J::Null, J::U),
    )]);
    if let Some(stats) = scene.stats() {
        record.push("presenter", evidence::scene_stats(&stats));
    }
    record.push("service", evidence::service_stats(&scene.service.stats()));
    record
}

/// A republication of the identical scene, a new generation each time: the first quad is set to the position it has.
pub(super) struct Republish {
    pub(super) key: QuadKey,
    pub(super) at: (f64, f64),
}

impl Republish {
    pub(super) fn tick(&self, scene: &mut Scene) -> bool {
        let _ = scene.writer.set_position(self.key, self.at.0, self.at.1);
        scene.writer.publish()
    }
}
