//! Verification views and workload phases (`verify`, `loads`, `static_scene`, `churn`, `heterogeneous`).

use std::time::{Duration, Instant};

use ck_render_2d::{MetricsWindow, now_ns};

use crate::evidence;
use crate::json::J;
use crate::layout;
use crate::rig::{Cadence, PERIOD_NS, Scene};

use super::loading_and_measurement::{
    Republish, build_full_scene, load_all, load_record, measure, measured_record, memory,
    ready_and_failed, set_a, wait_drawn,
};
use super::{
    FOREGROUND_TEXTURES, Foreground, PER_UPDATE, READ_WITHIN, READY_BOUND, Units, check_drawable,
};

// ---------------------------------------------------------------------------------------------
// Phase: the verification views
// ---------------------------------------------------------------------------------------------

/// K2's cell `index`: the first verification view's cell of that number, which shows texture `index`.
pub(super) fn k2_cell(index: usize) -> layout::Placed {
    layout::view_quad(0, u32::try_from(index).unwrap_or(u32::MAX))
}

/// The number the 16 code cells of `cell` show in `frame` (BGRA), read at their centres, or `None` when the code is not valid.
pub(super) fn decode_cell(
    frame: &ck_gpu_metal::CapturedFrame,
    cell: &layout::Placed,
) -> Option<u32> {
    let stride = frame.width as usize * 4;
    let mut bits = [false; 16];
    for (c, bit) in (0_u8..16).zip(bits.iter_mut()) {
        let (cx, cy) = (c % 4, c / 4);
        let x = cell.x + (f64::from(cx) + 0.5) * cell.width / 4.0;
        let y = cell.y + (f64::from(cy) + 0.5) * cell.height / 4.0;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a centre inside the 1920 x 1080 drawable"
        )]
        let (px, py) = (x as usize, y as usize);
        let at = py * stride + px * 4;
        // BGRA: a white code cell is bright in every channel.
        *bit = frame.pixels[at] > 127 && frame.pixels[at + 1] > 127 && frame.pixels[at + 2] > 127;
    }
    layout::decode_bits(&bits)
}

/// Decodes `frame` (BGRA) as a verification view: for each of its 4,096 cells the 16 code cells at their centres, and compares the
/// decoded number with the texture the cell should show. Returns `(correct, wrong)` and the first few mismatches.
fn decode_view(frame: &ck_gpu_metal::CapturedFrame, view: u32) -> (u32, u32, Vec<String>) {
    let (mut correct, mut wrong) = (0, 0);
    let mut examples = Vec::new();
    for index in 0..layout::VIEW_SIDE * layout::VIEW_SIDE {
        let cell = layout::view_quad(view, index);
        let decoded = decode_cell(frame, &cell);
        if decoded == Some(cell.texture) {
            correct += 1;
        } else {
            wrong += 1;
            if examples.len() < 10 {
                examples.push(format!(
                    "view {view} cell {index}: texture {} decoded as {decoded:?}",
                    cell.texture,
                ));
            }
        }
    }
    (correct, wrong, examples)
}

/// Waits for the capture of the frame that drew everything committed so far (every committed frame captured), and returns it.
pub(super) fn latest_capture(
    scene: &Scene,
    bound: Duration,
) -> Result<ck_gpu_metal::CapturedFrame, String> {
    let limit = Instant::now() + bound;
    loop {
        let frames = scene.stats().map_or(0, |stats| stats.frames);
        let captures = scene.observer.captures();
        if frames != 0 && i64::try_from(frames).is_ok_and(|frames| captures >= frames) {
            return scene
                .observer
                .captured_frame()
                .ok_or_else(|| "no captured frame".to_owned());
        }
        if Instant::now() >= limit {
            return Err(format!(
                "{captures} captures of {frames} frames in {bound:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The latest completed capture as an identified frame: the observer's capture count `n` is read first and frame `n - 1` (0-based, in
/// commit order) is fetched by that index, so the frame is the one named and not whichever finished later. Returns its index.
pub(super) fn identified_capture(scene: &Scene) -> Option<(u64, ck_gpu_metal::CapturedFrame)> {
    let index = u64::try_from(scene.observer.captures())
        .ok()?
        .checked_sub(1)?;
    let frame = scene
        .observer
        .captured_frame_at(u32::try_from(index).ok()?)?;
    Some((index, frame))
}

/// The correctness pass (Metal validation on): all 32,768 textures sampled at the right place through 8 views, the distinct-identity
/// count, and the full scene's counters.
#[expect(
    clippy::too_many_lines,
    reason = "one phase is one sequential protocol whose steps read best in order"
)]
pub(crate) fn verify(scene: &mut Scene) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let units = Units(scale);
    let mut foreground = Foreground::new(scene, units)?;
    let names = set_a(layout::SET_A);
    let loaded = load_all(scene, &names, PER_UPDATE, &mut foreground, true)?;
    foreground.remove(scene);
    // The scene is empty before the first view: a frame of no quads is drawn, so that every later wait is for the view's own frame.
    wait_drawn(scene, 0, Duration::from_secs(60))?;

    let mut views = Vec::new();
    let (mut correct_total, mut wrong_total) = (0_u32, 0_u32);
    for view in 0..layout::VIEWS {
        // The view's quads, over the live textures.
        let mut quads = Vec::with_capacity(4096);
        for index in 0..layout::VIEW_SIDE * layout::VIEW_SIDE {
            let placed = layout::view_quad(view, index);
            let reference = scene
                .service
                .retain(loaded.keys[placed.texture as usize])
                .map_err(|error| format!("view {view}: {error:?}"))?;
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
                    .map_err(|error| format!("view {view}: {error:?}"))?,
            );
        }
        let _ = scene.writer.publish();
        wait_drawn(scene, 4096, Duration::from_secs(60))?;
        let frame = latest_capture(scene, Duration::from_secs(60))?;
        // The captured frame is of the view's own scene: 4,096 instances, none the checker.
        let stats = scene.stats().ok_or("no presenter stats")?;
        if (frame.width, frame.height) != (layout::DRAWABLE_WIDTH, layout::DRAWABLE_HEIGHT) {
            return Err(format!("a capture of {} x {}", frame.width, frame.height));
        }
        let (correct, wrong, examples) = decode_view(&frame, view);
        correct_total += correct;
        wrong_total += wrong;
        views.push(J::o([
            ("view", J::U(u64::from(view))),
            ("correct", J::U(u64::from(correct))),
            ("wrong", J::U(u64::from(wrong))),
            ("instances", J::U(stats.last.instances)),
            ("resolved", J::U(stats.last.resolved)),
            ("checker", J::U(stats.last.checker)),
            ("examples", J::A(examples.into_iter().map(J::S).collect())),
        ]));
        for quad in quads {
            let _ = scene.writer.destroy_quad(quad);
        }
        let _ = scene.writer.publish();
        wait_drawn(scene, 0, Duration::from_secs(60))?;
    }

    // The full scene: 65,536 quads, painter order and overlap; the counters say how many distinct revisions it pinned.
    let quads = build_full_scene(scene, &loaded.keys, units)?;
    let _ = scene.writer.publish();
    wait_drawn(
        scene,
        u64::from(layout::SCENE_QUADS),
        Duration::from_secs(60),
    )?;
    let full = scene.stats().ok_or("no presenter stats")?;
    // The store created set A's 32,768 textures and the foreground's one (the bindless path pins its table, not each revision, so
    // the frame's `pinned` is 0 here and is only reported).
    let distinct_ok = full.last.checker == 0
        && full.last.resolved == u64::from(layout::SCENE_QUADS)
        && full.last.slot_skipped == 0
        && full.last.skipped == 0
        && full.last.dropped == 0
        && full.textures_created == u64::from(layout::SET_A) + FOREGROUND_TEXTURES;
    for quad in quads {
        let _ = scene.writer.destroy_quad(quad);
    }
    let _ = scene.writer.publish();
    for key in &loaded.keys {
        let _ = scene.service.release(*key);
    }

    let mut record = J::o([
        ("phase", J::s("verify")),
        (
            "drawable",
            J::A(vec![
                J::U(u64::from(layout::DRAWABLE_WIDTH)),
                J::U(u64::from(layout::DRAWABLE_HEIGHT)),
            ]),
        ),
        ("backing_scale", J::F(scale)),
        ("load", load_record(&loaded, "set A")),
        ("views", J::A(views)),
        ("decoded_correct", J::U(u64::from(correct_total))),
        ("decoded_wrong", J::U(u64::from(wrong_total))),
        ("full_scene", evidence::scene_stats(&full)),
        ("distinct_identities_ok", J::Bool(distinct_ok)),
        (
            "distinct_identities_method",
            J::s(
                "the full scene's last frame drew 65,536 resolved instances with no checker and no skipped, dropped or slot-skipped instance, the store created exactly 32,768 textures for set A plus the foreground's one, and all 32,768 identity codes decoded in their own cells through the 8 views (a proxy: the presenter exposes no count of the table's non-checker resource IDs)",
            ),
        ),
    ]);
    let passed = correct_total == layout::SET_A && wrong_total == 0 && distinct_ok;
    record.push("passed", J::Bool(passed));
    if passed {
        Ok(record)
    } else {
        Err(format!("the verification failed: {}", record.render()))
    }
}

// ---------------------------------------------------------------------------------------------
// Phase: the load rates
// ---------------------------------------------------------------------------------------------

/// L-cold and L-warm: set A twice, 128 creations per update at 60 Hz, a foreground quad moving. Reported by the service's own
/// timestamps; the warm run's rate is the gate (at least 1,024 loads per second).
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
    let gate = warm_rate >= 1024.0;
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
        ("warm_loads_per_second_gate", J::F(1024.0)),
        ("warm_gate_passed", J::Bool(gate)),
        ("memory", memory(scene)),
    ]);
    record.push("passed", J::Bool(gate));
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
    let (passed, verdict) = measured.reading.as_ref().map_or_else(
        || {
            (
                false,
                J::o([
                    ("passed", J::Bool(false)),
                    ("reasons", J::A(vec![J::s("no reading")])),
                ]),
            )
        },
        evidence::static_verdict,
    );
    let mut record = J::o([
        ("phase", J::s(label)),
        ("load", load_record(&loaded, "set A")),
        ("window", measured_record(&measured)),
        ("verdict", verdict),
        ("memory", memory(scene)),
    ]);
    // Only the bindless run is a gate; the ordinary run is the baseline (insufficient samples only withdraw the comparison).
    record.push("gated", J::Bool(label == "static-bindless"));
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
