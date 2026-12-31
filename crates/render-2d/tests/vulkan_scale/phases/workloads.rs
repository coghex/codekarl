//! Measurement window helpers and workload phases (`loads`, `static_scene`, `churn`, `heterogeneous`).

use std::time::{Duration, Instant};

use ck_render_2d::QuadKey;
use ck_render_2d::vulkan_timing::{MetricsReading, MetricsWindow};

use crate::evidence::{self, SAMPLE_NS, WARM_UP_NS};
use crate::json::J;
use crate::layout;
use crate::rig::{Cadence, PERIOD_NS, Scene, now_ns};

use super::loading_and_scene::{
    build_full_scene, load_all, load_record, ready_and_failed, set_a, wait_drawn,
};
use super::{
    Foreground, LOAD_REFERENCE_PER_SECOND, METAL_WARM_LOADS_PER_SECOND, PER_UPDATE, READ_WITHIN,
    READY_BOUND, Units, check_drawable,
};

// ---------------------------------------------------------------------------------------------
// Measurement
// ---------------------------------------------------------------------------------------------

/// What a window run produced.
pub(super) struct Measured {
    pub(super) reading: Option<MetricsReading>,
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
        record.push(
            "presenter",
            evidence::scene_stats(&stats.scene, scene.allocations()),
        );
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

// ---------------------------------------------------------------------------------------------
// Phase: the load rates
// ---------------------------------------------------------------------------------------------

/// L-cold and L-warm: set A twice, 128 creations per update at 60 Hz, a foreground quad moving. Reported by the service's own
/// timestamps. The warm run's rate is printed beside the reference of 1,024 loads per second and CK-130's Metal figure; it is **not a
/// gate on Vulkan**. Correctness is that both loads complete (a load that fails or does not finish returns an error).
pub(crate) fn loads(scene: &mut Scene) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let mut foreground = Foreground::new(scene, Units(scale))?;
    let names = set_a(layout::SET_A);
    // The window of this phase is the work itself (the load is shorter than the 5 s warm-up): from the first load to the last
    // ready, ended afterwards.
    let t0 = now_ns();
    scene.request_window(MetricsWindow {
        id: 1,
        start: t0 + 250_000_000,
        end: None,
    })?;
    let cold = load_all(scene, &names, PER_UPDATE, &mut foreground, true)?;
    // The registry holds 65,536 textures: two live copies of set A (and the foreground) would not fit, so the cold set is released and
    // retired before the same files are loaded again.
    for key in &cold.keys {
        let _ = scene.service.release(*key);
    }
    let drain_start = Instant::now();
    let mut cadence = Cadence::starting_at(now_ns());
    let drained = loop {
        let stats = scene.service.stats();
        if stats.registry.live + stats.registry.retiring <= 1 {
            break true;
        }
        if drain_start.elapsed() >= Duration::from_secs(60) {
            break false;
        }
        foreground.tick(scene);
        cadence.tick();
    };
    if !drained {
        return Err("the cold set did not retire within 60 s".to_owned());
    }
    let drain_seconds = drain_start.elapsed().as_secs_f64();
    let warm = load_all(scene, &names, PER_UPDATE, &mut foreground, true)?;
    let end = now_ns() + 250_000_000;
    scene.end_window(1, end)?;
    let mut cadence = Cadence::starting_at(now_ns());
    while now_ns() < end + PERIOD_NS {
        foreground.tick(scene);
        cadence.tick();
    }
    let reading = scene.read_window(1, READ_WITHIN);
    let warm_rate = {
        let span = warm.last_ready_ns.saturating_sub(warm.first_load_ns);
        #[expect(clippy::cast_precision_loss, reason = "counts far below 2^53")]
        if span == 0 {
            0.0
        } else {
            warm.keys.len() as f64 / (span as f64 / 1e9)
        }
    };
    let reference_met = warm_rate >= LOAD_REFERENCE_PER_SECOND;
    let mut record = J::o([
        ("phase", J::s("loads")),
        (
            "cold",
            load_record(
                &cold,
                "L-cold (first load of set A into a fresh directory; no cache purge)",
            ),
        ),
        (
            "warm",
            load_record(&warm, "L-warm (the same immediately after, files cached)"),
        ),
        (
            "window",
            reading.as_ref().map_or(J::Null, evidence::reading),
        ),
        ("cold_set_retired_before_warm_seconds", J::F(drain_seconds)),
        ("warm_loads_per_second", J::F(warm_rate)),
        (
            "warm_loads_per_second_reference",
            J::o([
                ("gated", J::Bool(false)),
                (
                    "note",
                    J::s(
                        "the reference printed beside the figure; not a gate on Vulkan (owner, 2026-10-30)",
                    ),
                ),
                ("reference_per_second", J::F(LOAD_REFERENCE_PER_SECOND)),
                ("at_or_above_reference", J::Bool(reference_met)),
                ("metal_ck130_per_second", J::F(METAL_WARM_LOADS_PER_SECOND)),
                (
                    "ratio_to_metal",
                    J::F(warm_rate / METAL_WARM_LOADS_PER_SECOND),
                ),
            ]),
        ),
        ("memory", memory(scene)),
    ]);
    // Both loads came back complete (an incomplete one returned an error above): correctness holds whatever the rate.
    record.push("passed", J::Bool(true));
    for key in &warm.keys {
        let _ = scene.service.release(*key);
    }
    foreground.remove(scene);
    Ok(record)
}

// ---------------------------------------------------------------------------------------------
// Phase: the static scene (S-ordinary and S-bindless)
// ---------------------------------------------------------------------------------------------

/// S-ordinary or S-bindless: the full scene, static, republished (the identical scene, a new generation) at 60 Hz for the warm-up and
/// the sample window.
#[expect(
    clippy::too_many_lines,
    reason = "one phase is one sequential protocol whose steps read best in order"
)]
pub(crate) fn static_scene(scene: &mut Scene, label: &'static str) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let units = Units(scale);
    let mut foreground = Foreground::new(scene, units)?;
    let loaded = load_all(
        scene,
        &set_a(layout::SET_A),
        PER_UPDATE,
        &mut foreground,
        true,
    )?;
    foreground.remove(scene);
    let quads = build_full_scene(scene, &loaded.keys, units)?;
    let _ = scene.writer.publish();
    wait_drawn(
        scene,
        u64::from(layout::SCENE_QUADS),
        Duration::from_secs(60),
    )?;
    let first = layout::scene_quad(0, true);
    let republish = Republish {
        key: quads[0],
        at: (units.point(first.x), units.point(first.y)),
    };
    let measured = measure(scene, 1, |scene, _| republish.tick(scene))?;
    // The mode and the draw, from the frame the presenter built last (the scene is static, so every frame in the window is this one).
    let stats = scene.stats().ok_or("no presenter stats")?;
    let bindless = label == "static-bindless";
    let notice = scene.binding_notice();
    let mut reasons: Vec<J> = Vec::new();
    if stats.last.instances != u64::from(layout::SCENE_QUADS)
        || stats.last.resolved != u64::from(layout::SCENE_QUADS)
        || stats.last.checker != 0
    {
        reasons.push(J::s(format!(
            "the last frame drew {} instances, {} resolved, {} checker; {} resolved and no checker were required",
            stats.last.instances,
            stats.last.resolved,
            stats.last.checker,
            layout::SCENE_QUADS
        )));
    }
    if bindless {
        if stats.bindless_slots != 131_072 {
            reasons.push(J::s(format!(
                "the bindless table has {} slots, not 131,072 (the ordinary mode or a fallback ran)",
                stats.bindless_slots
            )));
        }
        match &notice {
            Some(notice) if !notice.fallback => {}
            Some(notice) => reasons.push(J::s(format!(
                "the binding notice is the fallback one: {}",
                notice.text
            ))),
            None => reasons.push(J::s("no binding notice was reported".to_owned())),
        }
        if stats.last.batches != 1 {
            reasons.push(J::s(format!(
                "{} draw calls for the frame, not one",
                stats.last.batches
            )));
        }
    } else if stats.bindless_slots != 0 {
        reasons.push(J::s(format!(
            "the per-revision baseline ran with a bindless table of {} slots",
            stats.bindless_slots
        )));
    }
    let passed = reasons.is_empty();
    let reference = measured
        .reading
        .as_ref()
        .map_or(J::Null, evidence::reference_reading);
    let mut record = J::o([
        ("phase", J::s(label)),
        ("load", load_record(&loaded, "set A")),
        ("window", measured_record(&measured)),
        ("reference", reference),
        (
            "mode",
            J::o([
                ("bindless", J::Bool(bindless)),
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
        (
            "correctness",
            J::o([("passed", J::Bool(passed)), ("reasons", J::A(reasons))]),
        ),
        ("memory", memory(scene)),
    ]);
    // Timings are reported, not gated; both runs gate on their correctness (the mode they ran in and the draw they made).
    record.push("gated", J::Bool(false));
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

// ---------------------------------------------------------------------------------------------
// Phase: churn
// ---------------------------------------------------------------------------------------------

/// Textures reloaded and textures released and recreated per update.
const CHURN: usize = 64;

/// C: for 30 s (after the warm-up) every update reloads 64 textures and releases and recreates 64 textures with their quads, with
/// frames in flight. Correctness is asserted: nothing fails, every texture that was created is retired at the end.
#[expect(
    clippy::too_many_lines,
    reason = "one phase is one sequential protocol whose steps read best in order"
)]
pub(crate) fn churn(scene: &mut Scene) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let units = Units(scale);
    let mut foreground = Foreground::new(scene, units)?;
    let names = set_a(layout::SET_A);
    let loaded = load_all(scene, &names, PER_UPDATE, &mut foreground, true)?;
    foreground.remove(scene);
    let mut keys = loaded.keys.clone();
    let mut quads = build_full_scene(scene, &keys, units)?;
    let _ = scene.writer.publish();
    wait_drawn(
        scene,
        u64::from(layout::SCENE_QUADS),
        Duration::from_secs(60),
    )?;

    let (mut reload_at, mut recreate_at) = (0_usize, 0_usize);
    let (mut reloads, mut recreated, mut refused) = (0_u64, 0_u64, 0_u64);
    let measured = measure(scene, 1, |scene, _| {
        for _ in 0..CHURN {
            // Reload: any texture, round-robin; a refusal (extra revisions busy) is counted.
            let key = keys[reload_at % keys.len()];
            reload_at += 1;
            match scene.service.reload(key) {
                Ok(_) => reloads += 1,
                Err(_) => refused += 1,
            }
        }
        for _ in 0..CHURN {
            // Release and recreate an odd texture (it has only its pass-0 quad): the quad and the public token go, a new load and
            // a new quad take their place.
            let t = (2 * (recreate_at % (keys.len() / 2)) + 1) % keys.len();
            recreate_at += 1;
            let placed = layout::scene_quad(u32::try_from(t).unwrap_or(0), true);
            let _ = scene.writer.destroy_quad(quads[t]);
            let _ = scene.service.release(keys[t]);
            match scene
                .service
                .load(&layout::set_a_name(u32::try_from(t).unwrap_or(0)))
            {
                Ok(key) => {
                    keys[t] = key;
                    if let Ok(reference) = scene.service.retain(key)
                        && let Ok(quad) = scene.writer.create_quad(
                            reference,
                            units.point(placed.x),
                            units.point(placed.y),
                            units.point(placed.width),
                            units.point(placed.height),
                        )
                    {
                        quads[t] = quad;
                        recreated += 1;
                    }
                }
                Err(_) => refused += 1,
            }
        }
        scene.writer.publish()
    })?;
    // The churn stops; everything still in flight lands.
    let deadline = Instant::now() + READY_BOUND;
    let (mut ready, mut failed);
    loop {
        (ready, failed) = ready_and_failed(&scene.service, &keys);
        if ready + failed == keys.len() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let created = scene.stats().map_or(0, |stats| stats.textures_created);
    let mut record = J::o([
        ("phase", J::s("churn")),
        (
            "per_update",
            J::o([
                ("reloads", J::U(CHURN as u64)),
                ("recreations", J::U(CHURN as u64)),
            ]),
        ),
        ("reloads", J::U(reloads)),
        ("recreated", J::U(recreated)),
        ("refused", J::U(refused)),
        ("ready_at_end", J::U(ready as u64)),
        ("failed_at_end", J::U(failed as u64)),
        ("textures_created", J::U(created)),
        ("window", measured_record(&measured)),
        ("memory", memory(scene)),
    ]);
    for quad in quads {
        let _ = scene.writer.destroy_quad(quad);
    }
    let _ = scene.writer.publish();
    for key in &keys {
        let _ = scene.service.release(*key);
    }
    // Every created texture is retired: nothing live or retiring remains once the backend has processed the retirements.
    let deadline = Instant::now() + Duration::from_secs(60);
    let retired = loop {
        let stats = scene.service.stats();
        if stats.registry.live == 0 && stats.registry.retiring == 0 {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    record.push("all_retired", J::Bool(retired));
    let passed = failed == 0 && ready == keys.len() && retired;
    record.push("passed", J::Bool(passed));
    if passed {
        Ok(record)
    } else {
        Err(format!(
            "the churn run failed its correctness checks: {}",
            record.render()
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// Phase: heterogeneous sizes
// ---------------------------------------------------------------------------------------------

/// H: set B (248 images, about 338 MiB decoded) drawn in a 16 x 16 grid, republished at 60 Hz; reported (memory and frame times).
pub(crate) fn heterogeneous(scene: &mut Scene) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let units = Units(scale);
    let mut foreground = Foreground::new(scene, units)?;
    let names: Vec<String> = (0..layout::set_b_count()).map(layout::set_b_name).collect();
    let loaded = load_all(scene, &names, 16, &mut foreground, true)?;
    foreground.remove(scene);
    let (cell_w, cell_h) = (
        f64::from(layout::DRAWABLE_WIDTH) / 16.0,
        f64::from(layout::DRAWABLE_HEIGHT) / 16.0,
    );
    let mut quads = Vec::new();
    for (n, key) in loaded.keys.iter().enumerate() {
        let (column, row) = (n % 16, n / 16);
        let reference = scene
            .service
            .retain(*key)
            .map_err(|error| format!("set B image {n}: {error:?}"))?;
        #[expect(clippy::cast_precision_loss, reason = "a grid index")]
        quads.push(
            scene
                .writer
                .create_quad(
                    reference,
                    units.point(column as f64 * cell_w),
                    units.point(row as f64 * cell_h),
                    units.point(cell_w),
                    units.point(cell_h),
                )
                .map_err(|error| format!("set B image {n}: {error:?}"))?,
        );
    }
    let _ = scene.writer.publish();
    wait_drawn(scene, loaded.keys.len() as u64, Duration::from_secs(60))?;
    let republish = Republish {
        key: quads[0],
        at: (0.0, 0.0),
    };
    let measured = measure(scene, 1, |scene, _| republish.tick(scene))?;
    let record = J::o([
        ("phase", J::s("heterogeneous")),
        ("images", J::U(loaded.keys.len() as u64)),
        ("decoded_bytes", J::U(layout::set_b_bytes())),
        ("load", load_record(&loaded, "set B")),
        ("window", measured_record(&measured)),
        ("memory", memory(scene)),
        ("passed", J::Bool(true)),
    ]);
    for quad in quads {
        let _ = scene.writer.destroy_quad(quad);
    }
    let _ = scene.writer.publish();
    for key in &loaded.keys {
        let _ = scene.service.release(*key);
    }
    Ok(record)
}
