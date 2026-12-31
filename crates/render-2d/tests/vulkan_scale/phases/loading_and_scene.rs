//! Texture loading, full/diagnostic scene setup, and draw completion helpers for Vulkan scale phases.

use std::time::{Duration, Instant};

use ck_render_2d::QuadKey;
use ck_resources::{AdmitError, ResourceService, StatusState, TextureKey};

use crate::diagnostic::Cell;
use crate::evidence;
use crate::json::J;
use crate::layout;
use crate::rig::{Cadence, Committed, Scene, now_ns};

use super::workloads::{Republish, measure, measured_record, memory};
use super::{FOREGROUND_TEXTURES, Foreground, PER_UPDATE, READY_BOUND, Units, check_drawable};

// ---------------------------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------------------------

/// What a load run measured by the service's and the presenter's own clocks.
pub(super) struct Loaded {
    pub(super) keys: Vec<TextureKey>,
    /// The clock just before the first `load`: the ledger's own clock, the one every adoption time below is stamped on (read through
    /// `ck_gpu_vulkan::ledger_clock_ns`, which is also the harness's clock), so the load's span is one subtraction on one clock.
    pub(super) first_load_ns: u64,
    /// The presenter's first and last adoption boundary (the first is the foreground texture's, adopted before the load began).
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

/// K3's verdict: at least one of the big images is ready and at least one is refused, every refusal has its message, and every message
/// is the backend's texture-bytes reason. A refusal with no text, or for another reason (the allocation-count limit, a native device
/// failure, another budget), is not a texture-bytes refusal.
pub(crate) fn k3_verdict(ready: usize, failed: usize, messages: &[String]) -> bool {
    ready >= 1
        && failed >= 1
        && messages.len() == failed
        && messages
            .iter()
            .all(|message| message.contains(TEXTURE_BYTES_REASON))
}

/// The reason the Vulkan backend gives a texture the texture-bytes budget refuses (`crates/gpu-vulkan/src/textures.rs`).
pub(super) const TEXTURE_BYTES_REASON: &str = "texture_bytes budget:";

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
    // The service says ready once the upload completed; the presenter counts the revision at its next boundary, a frame later at most.
    let settle = Instant::now() + Duration::from_secs(10);
    let stats = loop {
        let stats = scene
            .stats()
            .ok_or("the presenter gave no stats after the load")?;
        if stats.textures_ready >= before + keys.len() as u64 {
            break stats;
        }
        if Instant::now() >= settle {
            return Err(format!(
                "the presenter adopted {} revisions for {} loads",
                stats.textures_ready - before,
                keys.len()
            ));
        }
        foreground.tick(scene);
        cadence.tick();
    };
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

/// Builds a CK-168 scene using a uniform texture-index mapping and CK-130's fixed geometry.
fn build_diagnostic_scene(
    scene: &mut Scene,
    keys: &[TextureKey],
    cell: Cell,
    units: Units,
) -> Result<Vec<QuadKey>, String> {
    let mut quads = Vec::with_capacity(cell.quads as usize);
    for index in 0..cell.quads {
        let placed = crate::diagnostic::placement(index, cell.sampled_textures)
            .ok_or_else(|| format!("diagnostic quad {index} has no valid texture mapping"))?;
        let reference = scene
            .service
            .retain(keys[placed.texture as usize])
            .map_err(|error| format!("diagnostic quad {index}: {error:?}"))?;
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
                .map_err(|error| format!("diagnostic quad {index}: {error:?}"))?,
        );
    }
    Ok(quads)
}

/// One CK-168 matrix cell: all textures become ready before the uniform sample mapping is drawn and measured.
#[expect(
    clippy::too_many_lines,
    reason = "one diagnostic cell is a single ordered load, draw, measure and evidence protocol"
)]
pub(crate) fn diagnostic_scene(scene: &mut Scene, cell: Cell) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let units = Units(scale);
    let mut foreground = Foreground::new(scene, units)?;
    let loaded = load_all(
        scene,
        &set_a(cell.live_textures),
        PER_UPDATE,
        &mut foreground,
        true,
    )?;
    foreground.remove(scene);
    let quads = build_diagnostic_scene(scene, &loaded.keys, cell, units)?;
    let _ = scene.writer.publish();
    wait_drawn(scene, u64::from(cell.quads), Duration::from_secs(60))?;
    let first = crate::diagnostic::placement(0, cell.sampled_textures)
        .ok_or("diagnostic mapping for the first quad was invalid")?;
    let republish = Republish {
        key: quads[0],
        at: (units.point(first.x), units.point(first.y)),
    };
    let measured = measure(scene, 1, |scene, _| republish.tick(scene))?;
    let stats = scene.stats().ok_or("no presenter stats")?;
    let notice = scene.binding_notice();
    let expected_slots = if cell.ordinary {
        0
    } else {
        cell.bindless_slots
    };
    let mut reasons = Vec::new();
    if loaded.keys.len() != cell.live_textures as usize {
        reasons.push(format!(
            "loaded {} textures, expected {}",
            loaded.keys.len(),
            cell.live_textures
        ));
    }
    if stats.last.instances != u64::from(cell.quads)
        || stats.last.resolved != u64::from(cell.quads)
        || stats.last.checker != 0
    {
        reasons.push(format!(
            "last frame has {} instances, {} resolved and {} checker; expected {} resolved with none checker",
            stats.last.instances, stats.last.resolved, stats.last.checker, cell.quads
        ));
    }
    if stats.bindless_slots != expected_slots {
        reasons.push(format!(
            "presenter has {} bindless slots, expected {expected_slots}",
            stats.bindless_slots
        ));
    }
    if !cell.ordinary && !matches!(notice.as_ref(), Some(notice) if !notice.fallback) {
        reasons.push("bindless mode did not report a non-fallback binding notice".to_owned());
    }
    if !cell.ordinary && stats.last.batches != 1 {
        reasons.push(format!(
            "bindless frame has {} batches, expected one",
            stats.last.batches
        ));
    }
    let passed = reasons.is_empty();
    let max_textures = u64::try_from(cell.max_textures)
        .map_err(|error| format!("max_textures does not fit the evidence integer: {error}"))?;
    let mut record = J::o([
        ("phase", J::s("diagnostic")),
        ("cell", J::s(cell.name)),
        (
            "configuration",
            J::o([
                ("live_textures", J::U(u64::from(cell.live_textures))),
                ("sampled_textures", J::U(u64::from(cell.sampled_textures))),
                ("quads", J::U(u64::from(cell.quads))),
                (
                    "mode",
                    J::s(if cell.ordinary {
                        "per-revision"
                    } else {
                        "bindless"
                    }),
                ),
                ("bindless_slots", J::U(u64::from(cell.bindless_slots))),
                ("max_textures", J::U(max_textures)),
                ("max_extra_revisions", J::U(1_024)),
                (
                    "checker",
                    J::o([
                        ("resident", J::Bool(stats.checker_resident)),
                        ("bytes", J::U(stats.checker_bytes)),
                    ]),
                ),
                (
                    "foreground",
                    J::o([
                        ("textures", J::U(FOREGROUND_TEXTURES)),
                        ("removed_before_measurement", J::Bool(true)),
                    ]),
                ),
            ]),
        ),
        (
            "mode",
            J::o([
                ("bindless", J::Bool(!cell.ordinary)),
                ("bindless_slots", J::U(u64::from(stats.bindless_slots))),
                (
                    "binding_notice",
                    notice.as_ref().map_or(J::Null, |notice| {
                        J::o([
                            ("fallback", J::Bool(notice.fallback)),
                            ("text", J::s(notice.text.clone())),
                        ])
                    }),
                ),
                ("draw_calls_last_frame", J::U(stats.last.batches)),
                ("instances_last_frame", J::U(stats.last.instances)),
                ("checker_last_frame", J::U(stats.last.checker)),
            ]),
        ),
        ("load", load_record(&loaded, "CK-168 set A")),
        ("window", measured_record(&measured)),
        (
            "reference",
            measured
                .reading
                .as_ref()
                .map_or(J::Null, evidence::reference_reading),
        ),
        (
            "correctness",
            J::o([
                ("passed", J::Bool(passed)),
                ("reasons", J::A(reasons.into_iter().map(J::s).collect())),
                (
                    "distinct_sampled_textures",
                    J::U(u64::from(cell.sampled_textures)),
                ),
                ("checker", J::U(stats.last.checker)),
            ]),
        ),
        ("memory", memory(scene)),
    ]);
    record.push("gated", J::Bool(true));
    record.push("passed", J::Bool(passed));
    for quad in quads {
        let _ = scene.writer.destroy_quad(quad);
    }
    let _ = scene.writer.publish();
    for key in &loaded.keys {
        let _ = scene.service.release(*key);
    }
    Ok(record)
}

/// Waits until the newest frame the presenter has **queued for presentation** (its own record of a committed frame, never a build that
/// was abandoned or held back) has `instances` instances, all resolved to a shown revision (none the checker), and returns that frame.
/// The caller changes the scene to a count different from the one before it, so the newest committed frame is the new scene's.
pub(super) fn wait_drawn(
    scene: &Scene,
    instances: u64,
    bound: Duration,
) -> Result<Committed, String> {
    let limit = Instant::now() + bound;
    loop {
        if let Some(stats) = scene.stats()
            && let Some(committed) = stats.committed
            && stats.last.instances == instances
            && stats.last.resolved == instances
            && stats.last.checker == 0
        {
            return Ok(committed);
        }
        if let Some(message) = scene.failure() {
            return Err(format!("the presenter failed: {message}"));
        }
        if Instant::now() >= limit {
            return Err(format!(
                "no committed frame of {instances} resolved instances in {bound:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
