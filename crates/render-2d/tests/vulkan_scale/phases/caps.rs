//! Cap-pressure phases (`caps` K0-K3 and `caps_min`).

use std::time::{Duration, Instant};

use ck_resources::{StatusState, TextureKey};

use crate::evidence;
use crate::json::J;
use crate::layout;
use crate::rig::{Cadence, Scene, now_ns};

use super::loading_and_scene::{
    TEXTURE_BYTES_REASON, count, k3_verdict, ready_and_failed, reason, set_a, wait_drawn,
};
use super::verify::{Decoded, TransitionFrames, capture_of, decode_cell, k2_cell, k2_verdict};
use super::workloads::memory;
use super::{
    CAPS_MIN_TEXTURE_BYTES, CAPS_TEXTURE_BYTES, FENCE_MARGIN_FRAMES, Foreground, K2_POLLS_PER_TICK,
    K2_RELOADS, K3_IMAGE_BYTES, K3_IMAGES, POOL_BLOCK_BYTES, READY_BOUND, Units, check_drawable,
};

// ---------------------------------------------------------------------------------------------
// Phase: caps at small sizes
// ---------------------------------------------------------------------------------------------

/// Waits until nothing is live or retiring (the backend processed every retirement), within `bound`.
fn wait_retired(scene: &Scene, bound: Duration) -> bool {
    let limit = Instant::now() + bound;
    loop {
        let stats = scene.service.stats();
        if stats.registry.live == 0 && stats.registry.retiring == 0 {
            return true;
        }
        if Instant::now() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What `caps-min` expects of its one request: refused, not ready, by the texture-bytes budget with the pool already at the ceiling
/// (`limit` of `limit` reserved).
pub(crate) fn caps_min_verdict(
    ready: usize,
    failed: usize,
    messages: &[String],
    limit: u64,
) -> bool {
    ready == 0
        && failed == 1
        && messages.len() == 1
        && messages[0].contains(TEXTURE_BYTES_REASON)
        && messages[0].contains(&format!("({limit} of {limit} reserved)"))
}

/// The start-up reservation (CK-162 part C r4): on a fresh presenter at CK-130's 64 MiB, before anything else was loaded, one 16 MiB image
/// of set B is requested. If the pool's ceiling is already reached at that point, the reservation that refuses K3 in `caps` is there
/// without any K1 or K2 history: the presenter's start-up state (the checker's block). That does **not** show that no range was also
/// left behind in the `caps` process (a checker-only block and a checker-plus-leak block reserve the same total), and nothing here claims it.
/// **Reported, not gated**: the job states what the one request did.
pub(crate) fn caps_min(scene: &mut Scene) -> Result<J, String> {
    check_drawable(scene)?;
    let mut cadence = Cadence::starting_at(now_ns());
    let key = scene
        .service
        .load(&layout::set_b_name(layout::set_b_count() - 1))
        .map_err(|error| format!("caps-min: the request was refused at admission: {error:?}"))?;
    let limit = Instant::now() + Duration::from_secs(60);
    let (mut ready, mut failed);
    loop {
        cadence.tick();
        (ready, failed) = ready_and_failed(&scene.service, std::slice::from_ref(&key));
        if ready + failed == 1 || Instant::now() >= limit {
            break;
        }
    }
    let mut messages = Vec::new();
    if let Ok(status) = scene.service.status(key)
        && status.state == StatusState::Failed
        && let Some(error) = status.error
    {
        messages.push(error.message().to_owned());
    }
    let _ = scene.service.release(key);
    let passed = caps_min_verdict(ready, failed, &messages, CAPS_MIN_TEXTURE_BYTES);
    let mut record = J::o([
        ("phase", J::s("caps-min")),
        ("texture_bytes_limit", J::U(CAPS_MIN_TEXTURE_BYTES)),
        ("requested", J::U(1)),
        ("ready", J::U(ready as u64)),
        ("refused", J::U(failed as u64)),
        ("messages", J::A(messages.into_iter().map(J::S).collect())),
        (
            "expectation",
            J::s(
                "refused by the texture-bytes budget with the pool at its ceiling (`<limit> of <limit> reserved`) before anything else was loaded",
            ),
        ),
        ("memory", memory(scene)),
    ]);
    record.push("passed", J::Bool(passed));
    Ok(record)
}

/// K1 to K3, with the small limits the worker was started with (`max_textures` 1,024, 64 extra revisions, 1,089 slots, `texture_bytes`
/// [`CAPS_TEXTURE_BYTES`]).
#[expect(
    clippy::too_many_lines,
    reason = "one phase is one sequential protocol whose steps read best in order"
)]
pub(crate) fn caps(scene: &mut Scene) -> Result<J, String> {
    let (_, scale) = check_drawable(scene)?;
    let units = Units(scale);
    // K1: 1,100 distinct set A loads: 1,024 admitted and 76 refused by the texture count. The foreground draws the first loaded
    // texture (the registry has no room for another).
    let names = set_a(1100);
    let mut cadence = Cadence::starting_at(now_ns());
    let mut keys = Vec::new();
    let mut refused: Vec<(String, u64)> = Vec::new();
    for name in &names {
        match scene.service.load(name) {
            Ok(key) => keys.push(key),
            Err(error) => count(&mut refused, reason(&error)),
        }
    }
    let mut foreground = Foreground::over(scene, units, keys[0])?;
    let limit = Instant::now() + READY_BOUND;
    loop {
        foreground.tick(scene);
        cadence.tick();
        let (ready, failed) = ready_and_failed(&scene.service, &keys);
        if failed != 0 {
            return Err(format!("K1: {failed} admitted loads failed"));
        }
        if ready == keys.len() {
            break;
        }
        if Instant::now() >= limit {
            return Err(format!("K1: only {ready} of {} ready", keys.len()));
        }
    }
    let k1 = J::o([
        ("requested", J::U(names.len() as u64)),
        ("admitted", J::U(keys.len() as u64)),
        (
            "refused",
            J::A(
                refused
                    .iter()
                    .map(|(reason, n)| {
                        J::o([("reason", J::s(reason.clone())), ("count", J::U(*n))])
                    })
                    .collect(),
            ),
        ),
    ]);
    let k1_ok = keys.len() == 1024
        && refused.len() == 1
        && refused[0].1 == 76
        && refused[0].0.starts_with("texture count");
    // K2: 65 reloads of distinct shown textures in one update: the backend holds at most 64 extra revisions; the one with no room waits
    // in the resource service with its shown revision unchanged; all 65 become shown; no refusal and no failure. What this harness can
    // observe: the 65 textures are drawn in identity cells (cell i shows texture i), every frame is captured, and **every frame
    // of a complete window is decoded in all 65 cells**: the window runs from a cursor taken after the baseline frame and before the reloads
    // to the end frame, no capture may be lost, unreadable or unidentified, the commit ordinals must be consecutive and reach both ends of the
    // interval the claim names, and the first frame committed after the requests is singled out. A
    // texture whose newest requested revision is not yet shown must still show its own identity (the old image stays up until the new
    // one is admitted: never the checker, never another image); the claim is "no frame across the transition shows a wrong image". Whether
    // a waiting texture was seen, and the number of such waiting revisions per tick, are recorded as data: the reloads can all be shown
    // within one frame of the requests (run 2: 65 shown within 13 frames), so no waiting state need be visible. The extra-revision count
    // and peak are not exposed by the presenter and so are not claimed.
    let sample: Vec<TextureKey> = keys.iter().take(K2_RELOADS).copied().collect();
    let mut cells = Vec::with_capacity(sample.len());
    for (index, key) in sample.iter().enumerate() {
        let placed = k2_cell(index);
        let reference = scene
            .service
            .retain(*key)
            .map_err(|error| format!("K2 cell {index}: {error:?}"))?;
        cells.push(
            scene
                .writer
                .create_quad(
                    reference,
                    units.point(placed.x),
                    units.point(placed.y),
                    units.point(placed.width),
                    units.point(placed.height),
                )
                .map_err(|error| format!("K2 cell {index}: {error:?}"))?,
        );
    }
    let _ = scene.writer.publish();
    // The foreground quad is drawn too (it was created first and is below the cells).
    let drawn = wait_drawn(scene, cells.len() as u64 + 1, Duration::from_secs(60))?;
    let baseline_frame = capture_of(scene, &drawn, Duration::from_secs(60))?;
    let baseline_wrong = (0..sample.len())
        .filter(|index| {
            let cell = k2_cell(*index);
            decode_cell(&baseline_frame, &cell) != Some(cell.texture)
        })
        .count();
    if baseline_wrong != 0 {
        return Err(format!(
            "K2: {baseline_wrong} of {} cells did not show their own identity before the reloads",
            sample.len()
        ));
    }
    // The window of the transition begins here: the baseline frame is decoded and the reloads are not yet requested, so a capture from
    // the cursor on belongs to the cell scene and to this frame or a later one.
    let baseline_index = drawn
        .ordinal
        .checked_sub(1)
        .ok_or("K2: the baseline frame has no ordinal")?;
    let cursor = scene.captures_cursor();
    let shown_before: Vec<u64> = sample
        .iter()
        .map(|key| {
            scene
                .service
                .status(*key)
                .ok()
                .and_then(|s| s.shown)
                .map_or(0, |s| s.revision)
        })
        .collect();
    let mut reload_refused = 0_u64;
    for key in &sample {
        if scene.service.reload(*key).is_err() {
            reload_refused += 1;
        }
    }
    // The frames committed so far: a capture of a frame whose index is at least this plus the fence margin was committed after every reload was requested.
    let frames_at_reload = scene
        .stats()
        .ok_or("K2: no presenter stats at the requests, so no frame fence")?
        .frames;
    let first_index_after_requests = frames_at_reload
        .checked_add(FENCE_MARGIN_FRAMES)
        .ok_or("K2: the frame fence at the requests overflowed")?;
    let (mut waiting_peak, mut shown_regressed) = (0_usize, 0_u64);
    let (mut ticks_with_waiting, mut waiting_cells_checked, mut waiting_cells_wrong) =
        (0_u64, 0_u64, 0_u64);
    let mut waiting_series: Vec<J> = Vec::new();
    let mut polls = 0_u64;
    let mut bound_sequences: Vec<J> = Vec::new();
    let mut frames = TransitionFrames::new(first_index_after_requests, cursor);
    let limit = Instant::now() + READY_BOUND;
    let all_shown = 'poll: loop {
        cadence.tick();
        foreground.tick(scene);
        // Several polls between ticks, so that the short wait of the reloaded textures is not missed.
        for _ in 0..K2_POLLS_PER_TICK {
            polls += 1;
            // Every frame captured since the last poll is decoded, in every cell, whether or not a texture is seen waiting. The
            // captures are read BEFORE the statuses: a texture still waiting in the status read that follows was waiting when those
            // frames were committed (a shown revision only advances). The frames that count for a waiting texture are those
            // committed after the reloads were requested (their index in commit order is at least the number of frames committed then).
            let fresh = frames.take(scene, sample.len());
            let after: Vec<&Decoded> = fresh.iter().filter(|frame| frame.after_requests).collect();
            let mut shown_new = 0;
            let mut waiting = 0;
            let mut waiting_checked_here = 0_u64;
            for (index, key) in sample.iter().enumerate() {
                let Ok(status) = scene.service.status(*key) else {
                    continue;
                };
                let revision = status.shown.map_or(0, |s| s.revision);
                let is_waiting = revision <= shown_before[index] && status.requested > revision;
                if revision > shown_before[index] {
                    shown_new += 1;
                } else if is_waiting {
                    waiting += 1;
                    // The shown revision of a waiting texture must be the one it had (a smaller number is a regression).
                    if revision < shown_before[index] {
                        shown_regressed += 1;
                    }
                    for frame in &after {
                        waiting_cells_checked += 1;
                        waiting_checked_here += 1;
                        if !frame.rights[index] {
                            waiting_cells_wrong += 1;
                        }
                    }
                }
                if status.state == StatusState::Failed {
                    return Err("K2: a reload failed".to_owned());
                }
            }
            if waiting_checked_here != 0
                && bound_sequences.len() < 200
                && let Some(frame) = after.last()
            {
                bound_sequences.push(J::o([
                    ("frame_index", J::U(frame.index)),
                    ("waiting_cells_decoded", J::U(waiting_checked_here)),
                ]));
            }
            if waiting != 0 {
                ticks_with_waiting += 1;
            }
            if waiting_series.len() < 600 {
                waiting_series.push(J::U(waiting as u64));
            }
            waiting_peak = waiting_peak.max(waiting);
            if shown_new == sample.len() {
                break 'poll true;
            }
            if Instant::now() >= limit {
                break 'poll false;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    };
    // Once every revision is shown, a frame committed after that is decoded: the cells still show their identities (the newest
    // revision is the same image). The frames committed when every revision was seen shown are counted, then frames are published
    // until a capture above that count exists, so the decoded frame cannot be one drawn before the all-shown read. Every frame captured
    // on the way is decoded too.
    let frames_at_all_shown = scene
        .stats()
        .ok_or("K2: no presenter stats after every revision was shown, so no frame fence")?
        .frames;
    let first_index_after_all_shown = frames_at_all_shown
        .checked_add(FENCE_MARGIN_FRAMES)
        .ok_or("K2: the frame fence after every revision was shown overflowed")?;
    let end_limit = Instant::now() + Duration::from_secs(60);
    let (end_index, end_wrong) = loop {
        cadence.tick();
        foreground.tick(scene);
        let fresh = frames.take(scene, sample.len());
        if let Some(end) = fresh
            .iter()
            .find(|frame| frame.index >= first_index_after_all_shown)
        {
            break (end.index, end.wrong());
        }
        if Instant::now() >= end_limit {
            return Err(format!(
                "K2: no capture of a frame from index {first_index_after_all_shown} on after every revision was shown"
            ));
        }
    };
    for cell in cells {
        let _ = scene.writer.destroy_quad(cell);
    }
    let _ = scene.writer.publish();
    let waiting_cell_seen = waiting_cells_checked >= 1;
    let any_cell_wrong = frames.wrong_cells;
    let coverage = frames.coverage(baseline_index, end_index);
    let k2 = J::o([
        ("reloads_requested", J::U(sample.len() as u64)),
        ("reload_refusals", J::U(reload_refused)),
        ("polls", J::U(polls)),
        ("peak_not_yet_shown", J::U(waiting_peak as u64)),
        ("ticks_with_a_waiting_revision", J::U(ticks_with_waiting)),
        ("waiting_revisions_per_tick", J::A(waiting_series)),
        (
            "shown_revision_regressed_while_waiting",
            J::U(shown_regressed),
        ),
        ("frames_committed_at_the_requests", J::U(frames_at_reload)),
        ("fence_margin_frames", J::U(FENCE_MARGIN_FRAMES)),
        (
            "first_capture_index_counted_after_the_requests",
            J::U(first_index_after_requests),
        ),
        ("frames_decoded", J::U(frames.decoded)),
        (
            "frames_decoded_committed_after_the_requests",
            J::U(frames.after_requests),
        ),
        (
            "capture_coverage",
            J::o([
                ("baseline_index", J::U(baseline_index)),
                ("first_required_index", J::U(first_index_after_requests)),
                ("last_required_index", J::U(end_index)),
                (
                    "first_decoded_index",
                    frames.ordinals.first().map_or(J::Null, |i| J::U(*i)),
                ),
                (
                    "last_decoded_index",
                    frames.ordinals.last().map_or(J::Null, |i| J::U(*i)),
                ),
                ("frames_retained", J::U(frames.ordinals.len() as u64)),
                ("captures_lost_before_read", J::U(frames.lost)),
                ("captures_unreadable", J::U(frames.unreadable)),
                ("captures_unidentified", J::U(frames.unidentified)),
                ("overflowed", J::Bool(frames.overflowed)),
                ("problem", coverage.clone().map_or(J::Null, J::S)),
            ]),
        ),
        (
            "first_frame_committed_after_the_requests",
            frames
                .first_after_requests
                .map_or(J::Null, |(index, wrong)| {
                    J::o([
                        ("frame_index", J::U(index)),
                        ("cells_decoded", J::U(sample.len() as u64)),
                        ("cells_wrong", J::U(wrong)),
                    ])
                }),
        ),
        (
            "waiting_cell_observations_by_capture",
            J::A(bound_sequences),
        ),
        (
            "frames_committed_when_all_were_shown",
            J::U(frames_at_all_shown),
        ),
        (
            "first_capture_index_accepted_after_all_shown",
            J::U(first_index_after_all_shown),
        ),
        ("end_capture_frame_index", J::U(end_index)),
        ("waiting_cells_checked", J::U(waiting_cells_checked)),
        ("waiting_cells_wrong", J::U(waiting_cells_wrong)),
        ("cells_wrong_in_any_decoded_frame", J::U(any_cell_wrong)),
        ("cells_wrong_before", J::U(baseline_wrong as u64)),
        ("cells_wrong_after_all_shown", J::U(end_wrong)),
        (
            "waiting_cell_seen_in_a_frame_committed_after_the_requests",
            J::Bool(waiting_cell_seen),
        ),
        ("all_shown_at_end", J::Bool(all_shown)),
        ("service", evidence::service_stats(&scene.service.stats())),
    ]);
    let k2_ok = k2_verdict(
        reload_refused,
        shown_regressed,
        any_cell_wrong,
        end_wrong,
        all_shown,
        coverage.as_deref(),
    ) && waiting_cells_wrong == 0;
    foreground.remove(scene);
    for key in &keys {
        let _ = scene.service.release(*key);
    }
    let retired = wait_retired(scene, Duration::from_secs(60));

    // K3: set B's 2048 x 2048 images are loaded until the texture bytes refuse one. The ceiling is the pool's first block (held from the
    // start by the checker, and by the textures of K1 and K2 while they live) plus four of these images, so some are admitted and the
    // rest refused whatever K1 and K2 left behind (CK-130 used 64 MiB, which on Vulkan is the first block alone).
    let mut big = Vec::new();
    let mut failed_texts = Vec::new();
    let mut failed_strings: Vec<String> = Vec::new();
    let first_big = layout::set_b_count() - K3_IMAGES;
    let mut cadence = Cadence::starting_at(now_ns());
    for n in first_big..layout::set_b_count() {
        if let Ok(key) = scene.service.load(&layout::set_b_name(n)) {
            big.push(key);
        }
    }
    let limit = Instant::now() + Duration::from_secs(120);
    let (mut ready, mut failed);
    loop {
        cadence.tick();
        (ready, failed) = ready_and_failed(&scene.service, &big);
        if ready + failed == big.len() || Instant::now() >= limit {
            break;
        }
    }
    for key in &big {
        if let Ok(status) = scene.service.status(*key)
            && status.state == StatusState::Failed
            && let Some(error) = status.error
        {
            failed_texts.push(J::s(error.message().to_owned()));
            failed_strings.push(error.message().to_owned());
        }
    }
    let k3 = J::o([
        ("texture_bytes_limit", J::U(CAPS_TEXTURE_BYTES)),
        ("pool_block_bytes", J::U(POOL_BLOCK_BYTES)),
        ("image_bytes", J::U(K3_IMAGE_BYTES)),
        ("requested", J::U(big.len() as u64)),
        ("ready", J::U(ready as u64)),
        ("refused_by_texture_bytes", J::U(failed as u64)),
        ("messages", J::A(failed_texts.clone())),
    ]);
    // Every failure carries the backend's own texture-bytes reason (`texture_bytes budget: ...`, which the allocation-count and native
    // device failures do not), and each one has its message: a failure without text, or for another reason, is not a texture-bytes
    // refusal.
    let k3_ok = k3_verdict(ready, failed, &failed_strings);
    for key in &big {
        let _ = scene.service.release(*key);
    }
    let passed = k1_ok && k2_ok && retired && k3_ok;
    let mut record = J::o([
        ("phase", J::s("caps")),
        ("k1_texture_count", k1),
        ("k1_ok", J::Bool(k1_ok)),
        ("k2_extra_revisions", k2),
        ("k2_ok", J::Bool(k2_ok)),
        (
            "k2_note",
            J::s(
                "NOT PROVEN HERE, waived by the owner (CK-130 review 1, F2, relayed by ck-manager; the part rests on the CK-113/CK-115 component evidence): the backend's extra-revision count and peak, and the reservation that holds a no-room revision, are not exposed by the presenter, so the <= 64 bound and the identification of which revision had no room are not claimed. Claimed: no refusal or failure, no regression of a shown revision, and no frame across the transition shows a wrong image: the window from a cursor taken after the baseline frame and before the reloads to the end frame is COMPLETE (no capture lost before it was read, none unreadable or without its committed record, the decoded frames consecutive in commit order, beginning after the baseline frame and covering the first frame committed after the requests through the end frame, or K2 fails by naming the gap), and every frame in it is decoded in all 65 cells; and the end state in a frame committed after every revision was seen shown. Reported as data, not claimed: how many cells were seen waiting in frames committed after the requests (it can be none: the reloads can be shown within a frame), the waiting count per tick, and the service's budget peaks.",
            ),
        ),
        ("k3_texture_bytes", k3),
        ("k3_ok", J::Bool(k3_ok)),
        ("retired_between", J::Bool(retired)),
        ("memory", memory(scene)),
    ]);
    record.push("passed", J::Bool(passed));
    Ok(record)
}
