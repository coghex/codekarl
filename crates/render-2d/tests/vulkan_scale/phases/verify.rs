//! Verification views (decode all 32,768 identities) and K2 transition-frame capture helpers.

use std::time::{Duration, Instant};

use ck_gpu_vulkan::FrameCapture;

use crate::evidence;
use crate::json::J;
use crate::layout;
use crate::rig::{Committed, Scene};

use super::loading_and_scene::{build_full_scene, load_all, load_record, set_a, wait_drawn};
use super::{
    Foreground, IDENTIFY_BOUND, K2_MAX_FRAMES, PER_UPDATE, Units, check_drawable,
    expected_textures_created,
};

// ---------------------------------------------------------------------------------------------
// Phase: the verification views
// ---------------------------------------------------------------------------------------------

/// K2's cell `index`: the first verification view's cell of that number, which shows texture `index`.
pub(super) fn k2_cell(index: usize) -> layout::Placed {
    layout::view_quad(0, u32::try_from(index).unwrap_or(u32::MAX))
}

/// The number the 16 code cells of `cell` show in `frame` (four bytes a pixel, white bright in every channel, so BGRA and RGBA alike), read at their centres, or `None` when the code is not valid.
pub(super) fn decode_cell(frame: &FrameCapture, cell: &layout::Placed) -> Option<u32> {
    let stride = frame.size.0 as usize * 4;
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
        *bit = frame.bytes[at] > 127 && frame.bytes[at + 1] > 127 && frame.bytes[at + 2] > 127;
    }
    layout::decode_bits(&bits)
}

/// Decodes `frame` as a verification view: for each of its 4,096 cells the 16 code cells at their centres, and compares the
/// decoded number with the texture the cell should show. Returns `(correct, wrong)` and the first few mismatches.
fn decode_view(frame: &FrameCapture, view: u32) -> (u32, u32, Vec<String>) {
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

/// A capture the decoder can read: four bytes a pixel, the whole drawable, the rows complete.
fn readable(frame: &FrameCapture) -> Result<(), String> {
    let (width, height) = frame.size;
    if frame.bytes.len() != width as usize * height as usize * 4 {
        return Err(format!(
            "a capture of {width} x {height} in {:?} holds {} bytes, not four a pixel",
            frame.format,
            frame.bytes.len()
        ));
    }
    Ok(())
}

/// Waits for the capture of the committed frame `drawn`: the one whose submission number it carries (a later or earlier frame of the
/// same scene is not it), and returns it.
pub(super) fn capture_of(
    scene: &Scene,
    drawn: &Committed,
    bound: Duration,
) -> Result<std::sync::Arc<FrameCapture>, String> {
    let limit = Instant::now() + bound;
    loop {
        let (found, newest) = scene.capture_with_submission(drawn.submission);
        if let Some(frame) = found {
            readable(&frame)?;
            return Ok(frame);
        }
        if newest.is_some_and(|newest| newest > drawn.submission) {
            return Err(format!(
                "the capture of submission {} was not kept: the newest is {} (the harness keeps the last 8)",
                drawn.submission,
                newest.unwrap_or(0)
            ));
        }
        if Instant::now() >= limit {
            return Err(format!(
                "no capture of submission {} in {bound:?}",
                drawn.submission
            ));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A captured frame decoded in the K2 cells.
pub(super) struct Decoded {
    /// The 0-based place of the frame in commit order.
    pub(super) index: u64,
    /// Committed after every reload was requested (by index, with the fence margin).
    pub(super) after_requests: bool,
    /// Whether cell `i` shows texture `i`.
    pub(super) rights: Vec<bool>,
}

impl Decoded {
    pub(super) fn wrong(&self) -> u64 {
        self.rights.iter().filter(|right| !**right).count() as u64
    }
}

/// What the K2 frames cover, for [`coverage_problem`].
pub(crate) struct Window<'a> {
    /// Captures that were gone before they were read (more than the last 8 arrived between two reads).
    pub(crate) lost: u64,
    /// Captures that could not be read as a frame.
    pub(crate) unreadable: u64,
    /// Captures with no committed record of their frame, after the bound.
    pub(crate) unidentified: u64,
    /// The commit ordinals (0-based) of the decoded frames, in the order taken.
    pub(crate) ordinals: &'a [u64],
    /// More frames were decoded than are retained.
    pub(crate) overflowed: bool,
    /// The commit ordinal of the baseline frame (the last one decoded before the window began).
    pub(crate) baseline_index: u64,
    /// The first and last frames the claim needs: the first committed after the requests (with the fence margin) and the end frame.
    pub(crate) first_required: u64,
    pub(crate) last_required: u64,
}

/// Why the decoded frames do not prove the transition, if they do not: the window must be complete (no capture lost, unreadable or
/// unidentified, the retained frames consecutive in commit order), must begin after the baseline frame (no earlier scene), and must
/// reach both ends of the interval the claim names.
pub(crate) fn coverage_problem(window: &Window<'_>) -> Option<String> {
    if window.overflowed {
        return Some(format!(
            "more than {K2_MAX_FRAMES} frames were decoded and the evidence is not retained"
        ));
    }
    if window.lost != 0 {
        return Some(format!(
            "{} captures were gone before they were read (more than 8 arrived between two reads)",
            window.lost
        ));
    }
    if window.unreadable != 0 {
        return Some(format!("{} captures could not be read", window.unreadable));
    }
    if window.unidentified != 0 {
        return Some(format!(
            "{} captures had no committed record of their frame",
            window.unidentified
        ));
    }
    let (Some(&first), Some(&last)) = (window.ordinals.first(), window.ordinals.last()) else {
        return Some("no frame was decoded".to_owned());
    };
    if first <= window.baseline_index {
        return Some(format!(
            "the window begins at frame {first}, not after the baseline frame {}: an earlier scene is in it",
            window.baseline_index
        ));
    }
    for pair in window.ordinals.windows(2) {
        if pair[1] != pair[0] + 1 {
            return Some(if pair[1] > pair[0] {
                format!(
                    "frames {} to {} have no decoded capture",
                    pair[0] + 1,
                    pair[1] - 1
                )
            } else {
                format!("frame {} came after frame {}", pair[1], pair[0])
            });
        }
    }
    if first > window.first_required {
        return Some(format!(
            "the first frame the claim needs, {}, was not decoded: the window begins at {first}",
            window.first_required
        ));
    }
    if last < window.last_required {
        return Some(format!(
            "the last frame the claim needs, {}, was not decoded: the window ends at {last}",
            window.last_required
        ));
    }
    None
}

/// K2's verdict: no refusal, no regression, no wrong cell in any decoded frame, every revision shown at the end in a frame decoded
/// after, and a complete window ([`coverage_problem`]).
pub(crate) fn k2_verdict(
    reload_refused: u64,
    shown_regressed: u64,
    wrong_cells: u64,
    end_wrong: u64,
    all_shown: bool,
    coverage: Option<&str>,
) -> bool {
    reload_refused == 0
        && shown_regressed == 0
        && wrong_cells == 0
        && end_wrong == 0
        && all_shown
        && coverage.is_none()
}

/// K2's frames: every capture from a cursor taken before the reloads is taken once, in order, identified by its submission number and
/// decoded in all the cells, so that no frame of the transition is looked at only when a poll happens to fall on it. A capture is
/// consumed only when it has been read as a frame and identified (or the bound for its record has passed, which is a defect counted
/// and failing K2), and the numbers of the captures that were gone before they were read are counted.
pub(super) struct TransitionFrames {
    /// The first index in commit order that counts as committed after the requests.
    first_after: u64,
    /// The sequence number of the next capture to take.
    next: u64,
    /// Since when the capture at `next` has had no committed record.
    pending_since: Option<Instant>,
    /// The commit ordinals decoded, in order.
    pub(super) ordinals: Vec<u64>,
    pub(super) overflowed: bool,
    pub(super) lost: u64,
    pub(super) unreadable: u64,
    pub(super) unidentified: u64,
    pub(super) decoded: u64,
    pub(super) after_requests: u64,
    /// Cells that did not show their own identity, over every decoded frame.
    pub(super) wrong_cells: u64,
    /// The first decoded frame committed after the requests: its index and wrong cells.
    pub(super) first_after_requests: Option<(u64, u64)>,
}

impl TransitionFrames {
    /// `cursor` is [`Scene::captures_cursor`], taken after the baseline frame was decoded and before the reloads were requested.
    pub(super) fn new(first_after: u64, cursor: u64) -> Self {
        Self {
            first_after,
            next: cursor,
            pending_since: None,
            ordinals: Vec::new(),
            overflowed: false,
            lost: 0,
            unreadable: 0,
            unidentified: 0,
            decoded: 0,
            after_requests: 0,
            wrong_cells: 0,
            first_after_requests: None,
        }
    }

    /// Takes the captures made since the last call, oldest first, and decodes the identified ones in `cells` cells.
    pub(super) fn take(&mut self, scene: &Scene, cells: usize) -> Vec<Decoded> {
        let mut taken = Vec::new();
        let (lost, kept) = scene.captures_since(self.next);
        self.lost += lost;
        self.next += lost;
        for (number, frame) in kept {
            if readable(&frame).is_err() {
                self.unreadable += 1;
                self.next = number + 1;
                self.pending_since = None;
                continue;
            }
            let Some(index) = scene
                .committed_ordinal_of(frame.submission)
                .and_then(|ordinal| ordinal.checked_sub(1))
            else {
                // The record of the committed frame is made by another thread and can lag: wait for it, then call it a defect.
                let since = *self.pending_since.get_or_insert_with(Instant::now);
                if since.elapsed() < IDENTIFY_BOUND {
                    break;
                }
                self.unidentified += 1;
                self.next = number + 1;
                self.pending_since = None;
                continue;
            };
            self.pending_since = None;
            self.next = number + 1;
            let rights: Vec<bool> = (0..cells)
                .map(|index| {
                    let cell = k2_cell(index);
                    decode_cell(&frame, &cell) == Some(cell.texture)
                })
                .collect();
            let decoded = Decoded {
                index,
                after_requests: index >= self.first_after,
                rights,
            };
            self.decoded += 1;
            self.wrong_cells += decoded.wrong();
            if self.ordinals.len() < K2_MAX_FRAMES {
                self.ordinals.push(index);
            } else {
                self.overflowed = true;
            }
            if decoded.after_requests {
                self.after_requests += 1;
                if self.first_after_requests.is_none() {
                    self.first_after_requests = Some((index, decoded.wrong()));
                }
            }
            taken.push(decoded);
        }
        taken
    }

    /// The coverage problem, if any, for the window that ends at `last_required`.
    pub(super) fn coverage(&self, baseline_index: u64, last_required: u64) -> Option<String> {
        coverage_problem(&Window {
            lost: self.lost,
            unreadable: self.unreadable,
            unidentified: self.unidentified,
            ordinals: &self.ordinals,
            overflowed: self.overflowed,
            baseline_index,
            first_required: self.first_after,
            last_required,
        })
    }
}

/// The correctness pass (the validation layer on): all 32,768 textures sampled at the right place through 8 views, the distinct-identity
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
        let drawn = wait_drawn(scene, 4096, Duration::from_secs(60))?;
        let frame = capture_of(scene, &drawn, Duration::from_secs(60))?;
        // The captured frame is of the view's own scene: 4,096 instances, none the checker.
        let stats = scene.stats().ok_or("no presenter stats")?;
        if frame.size != (layout::DRAWABLE_WIDTH, layout::DRAWABLE_HEIGHT) {
            return Err(format!("a capture of {} x {}", frame.size.0, frame.size.1));
        }
        let (correct, wrong, examples) = decode_view(&frame, view);
        correct_total += correct;
        wrong_total += wrong;
        views.push(J::o([
            ("view", J::U(u64::from(view))),
            ("frame_ordinal", J::U(drawn.ordinal)),
            ("frame_generation", drawn.generation.map_or(J::Null, J::U)),
            ("frame_submission", J::U(drawn.submission)),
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
    // The store created set A's 32,768 textures, the foreground's one and the checker (the bindless path pins its table, not each
    // revision, so the frame's `pinned` is 0 here and is only reported). Each term is recorded, so a failure names the term.
    let created_expected = expected_textures_created(full.checker_resident);
    let terms = [
        ("no_checker_instance", full.last.checker == 0),
        (
            "all_resolved",
            full.last.resolved == u64::from(layout::SCENE_QUADS),
        ),
        ("none_skipped", full.last.skipped == 0),
        ("none_dropped", full.last.dropped == 0),
        (
            "textures_created_as_expected",
            full.textures_created == created_expected,
        ),
    ];
    let distinct_ok = terms.iter().all(|(_, held)| *held);
    let terms_record = J::o(terms.map(|(name, held)| (name, J::Bool(held))));
    let last_frame = J::o([
        ("instances", J::U(full.last.instances)),
        ("resolved", J::U(full.last.resolved)),
        ("checker", J::U(full.last.checker)),
        ("skipped", J::U(full.last.skipped)),
        ("dropped", J::U(full.last.dropped)),
        ("draw_calls", J::U(full.last.batches)),
        ("textures_created", J::U(full.textures_created)),
        ("textures_created_expected", J::U(created_expected)),
        ("checker_resident", J::Bool(full.checker_resident)),
    ]);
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
        (
            "full_scene",
            evidence::scene_stats(&full.scene, scene.allocations()),
        ),
        ("full_scene_last_frame", last_frame),
        ("distinct_identities_terms", terms_record),
        ("distinct_identities_ok", J::Bool(distinct_ok)),
        (
            "distinct_identities_method",
            J::s(
                "the full scene's last frame drew 65,536 resolved instances with no checker and no skipped or dropped instance, the store created exactly 32,768 textures for set A plus the foreground's one and the checker (the Vulkan count includes it), and all 32,768 identity codes decoded in their own cells through the 8 views (a proxy: the presenter exposes no count of the table's non-checker resource IDs)",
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
