//! Off-screen private texture upload probe. The supervisor starts the worker with Metal validation
//! enabled before the first Metal object is created and gives every process wait a finite deadline.

use std::{
    env,
    ffi::{c_char, c_void},
    process::{Command, ExitCode, Stdio},
    ptr::NonNull,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicI32, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use ck_gpu_metal::{
    BindlessLimits, Completed, LedgerCleanup, LedgerEvent, LedgerLimits, MetalContext,
    OfferRefusal, PixelSource, TableView, TextureLedger, TextureLimits, TextureStore, TextureWakes,
    UploadItem,
};

const WORKER: &str = "--texture-worker";
const DEADLINE: Duration = Duration::from_secs(45);
const VERIFY_DEADLINE: Duration = Duration::from_secs(30);

fn report_class_t_margin(label: &str, elapsed: Duration, threshold: Duration) {
    if env::var("CK139_REPORT_T_MARGINS").as_deref() == Ok("1") {
        eprintln!(
            "CK139 class-T margin {label}: elapsed={elapsed:?}, threshold={threshold:?}, remaining={:?}",
            threshold.saturating_sub(elapsed)
        );
    }
}

unsafe extern "C" {
    fn ck_test_bindless_probe_new(
        context: *mut c_void,
        table: *mut c_void,
        library: *const u8,
        library_length: usize,
        slot: u32,
        hold_completion: i32,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn ck_test_bindless_probe_prepare(
        probe: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    fn ck_test_bindless_probe_commit(
        probe: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    fn ck_test_bindless_probe_gpu_done(probe: *mut c_void) -> i32;
    fn ck_test_bindless_probe_read(
        probe: *mut c_void,
        output: *mut u8,
        length: usize,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    fn ck_test_bindless_probe_open_gate(probe: *mut c_void);
    fn ck_test_bindless_table_entry(
        table: *mut c_void,
        slots: u32,
        slot: u32,
        resource_id: *mut u64,
    ) -> i32;
    fn ck_test_bindless_probe_free(probe: *mut c_void);
}

struct BindlessProbe(NonNull<c_void>);

impl BindlessProbe {
    fn new(
        context: &MetalContext,
        table: TableView,
        library: &[u8],
        hold_completion: bool,
    ) -> Result<Self, String> {
        if table.buffer.is_null() || table.slots < 8 {
            return Err("bindless probe requires the first eight table slots".to_owned());
        }
        let mut error = [0_u8; 1024];
        // SAFETY: the active ticket pins this table through the native probe and the library slice stays live for creation.
        let raw = unsafe {
            ck_test_bindless_probe_new(
                context.test_raw_handle(),
                table.buffer,
                library.as_ptr(),
                library.len(),
                0,
                i32::from(hold_completion),
                error.as_mut_ptr().cast(),
                error.len(),
            )
        };
        NonNull::new(raw).map(Self).ok_or_else(|| {
            String::from_utf8_lossy(&error)
                .trim_end_matches('\0')
                .to_owned()
        })
    }

    fn submit(&mut self) -> Result<(), String> {
        let mut error = [0_u8; 1024];
        // SAFETY: this wrapper uniquely owns the unsubmitted probe command.
        let prepared = unsafe {
            ck_test_bindless_probe_prepare(self.0.as_ptr(), error.as_mut_ptr().cast(), error.len())
        };
        if prepared != 0 {
            return Err(String::from_utf8_lossy(&error)
                .trim_end_matches('\0')
                .to_owned());
        }
        // SAFETY: the native probe was prepared and remains uniquely owned here.
        let committed = unsafe {
            ck_test_bindless_probe_commit(self.0.as_ptr(), error.as_mut_ptr().cast(), error.len())
        };
        if committed == 0 {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&error)
                .trim_end_matches('\0')
                .to_owned())
        }
    }

    fn gpu_done(&self) -> bool {
        // SAFETY: the probe holder remains live for this synchronous status read.
        unsafe { ck_test_bindless_probe_gpu_done(self.0.as_ptr()) != 0 }
    }

    fn open_gate(&self) {
        // SAFETY: the probe holder owns the completion gate.
        unsafe { ck_test_bindless_probe_open_gate(self.0.as_ptr()) };
    }

    fn readback(&self) -> Result<Vec<u8>, String> {
        let mut output = vec![0_u8; 8 * 4];
        let mut error = [0_u8; 1024];
        // SAFETY: output has the probe's exact eight-pixel length and the native holder is live.
        let result = unsafe {
            ck_test_bindless_probe_read(
                self.0.as_ptr(),
                output.as_mut_ptr(),
                output.len(),
                error.as_mut_ptr().cast(),
                error.len(),
            )
        };
        if result == 0 {
            Ok(output)
        } else {
            Err(String::from_utf8_lossy(&error)
                .trim_end_matches('\0')
                .to_owned())
        }
    }
}

impl Drop for BindlessProbe {
    fn drop(&mut self) {
        // SAFETY: consumes this unique test-only native probe holder and opens its gate first.
        unsafe { ck_test_bindless_probe_free(self.0.as_ptr()) };
    }
}

fn table_resource_id(table: TableView, slot: u32) -> Result<u64, String> {
    if table.buffer.is_null() || slot >= table.slots {
        return Err("invalid bindless table entry".to_owned());
    }
    let mut resource_id = 0_u64;
    // SAFETY: the table's frame ticket remains live and the native helper checks its bounds.
    let result = unsafe {
        ck_test_bindless_table_entry(table.buffer, table.slots, slot, &raw mut resource_id)
    };
    if result == 0 {
        Ok(resource_id)
    } else {
        Err("native bindless table entry read failed".to_owned())
    }
}

#[derive(Clone)]
struct Pixels {
    bytes: Vec<u8>,
    drops: Option<Arc<AtomicUsize>>,
}
struct PanickingPayload;
impl Drop for PanickingPayload {
    fn drop(&mut self) {
        panic!("negative control: panic payload drop");
    }
}
impl PixelSource for Pixels {
    fn pixels(&self) -> &[u8] {
        &self.bytes
    }
}
impl Drop for Pixels {
    fn drop(&mut self) {
        if let Some(drops) = &self.drops {
            drops.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the supervised worker keeps ordered footprint, pixel and throughput measurements together"
)]
fn worker() -> ExitCode {
    if env::var("MTL_DEBUG_LAYER").as_deref() != Ok("1")
        || env::var("MTL_SHADER_VALIDATION").as_deref() != Ok("1")
    {
        eprintln!("texture worker: Metal validation variables missing");
        return ExitCode::from(2);
    }
    let context = match MetalContext::new() {
        Ok(context) => context,
        Err(error) if error.to_string() == "No Metal device is available" => {
            eprintln!("texture worker: {error}");
            return ExitCode::from(77);
        }
        Err(error) => {
            eprintln!("texture worker: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !verify_hooks_do_not_hold_other_completions(&context) {
        return ExitCode::FAILURE;
    }
    let estimate = context.heap_texture_size_estimate(32, 32);
    let (port, mut owner) = match TextureStore::start(
        Arc::clone(&context),
        TextureLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("texture worker: {error}");
            return ExitCode::FAILURE;
        }
    };
    let bytes: Vec<u8> = (0_u16..32 * 32 * 4)
        .map(|i| (i % 251).to_le_bytes()[0])
        .collect();
    let pixels = Arc::new(Pixels {
        bytes: bytes.clone(),
        drops: None,
    });
    if port
        .offer(UploadItem {
            tag: 1_u32,
            width: 32,
            height: 32,
            pixels,
        })
        .is_err()
    {
        eprintln!("texture worker: first offer refused");
        return ExitCode::FAILURE;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    loop {
        owner.submit();
        owner.poll(&mut completed);
        if !completed.is_empty() {
            break;
        }
        if Instant::now() >= until {
            eprintln!("texture worker: upload timed out");
            return ExitCode::FAILURE;
        }
        thread::yield_now();
    }
    let item = completed.pop().expect("one result");
    let Completed::Ready(mut texture) = item else {
        eprintln!("texture worker: upload failed");
        return ExitCode::FAILURE;
    };
    println!(
        "measurement: 32x32 private texture allocatedSize={} heapEstimate={estimate}",
        texture.allocated_size
    );
    match texture.readback() {
        Ok(actual) if actual == bytes => println!("pixels: 32x32 byte-for-byte match"),
        Ok(_) => {
            eprintln!("texture worker: readback mismatch");
            return ExitCode::FAILURE;
        }
        Err(error) => {
            eprintln!("texture worker: readback failed: {error}");
            return ExitCode::FAILURE;
        }
    }
    drop(texture);
    if !verify_pixel_matrix(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_failure_paths(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_revision_ledger(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_bindless_residency_ledger(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_bindless_table_probe(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_charge_cap(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_failures(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_compat_hold(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_compat_slot_exhaustion(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_separate_completion_and_retirement(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_review_regressions(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_ledger_resolves_many_keys_linearly(&context) {
        return ExitCode::FAILURE;
    }
    if !verify_spare_ticket_maps(&context)
        || !verify_spare_oversized_map_is_not_kept(&context)
        || !verify_spare_limit_is_fixed_at_setup(&context)
    {
        return ExitCode::FAILURE;
    }
    let (private_rate, shared_images) = match measure_throughput(&port, &mut owner) {
        Ok(measurement) => measurement,
        Err(error) => {
            eprintln!("texture worker: throughput measurement failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let shared_elapsed = match context.measure_shared_replacement(32, 32, 2048, &shared_images) {
        Ok(elapsed) => elapsed,
        Err(error) => {
            eprintln!("texture worker: shared alternative failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let shared_rate = 2048.0 / shared_elapsed.as_secs_f64();
    println!(
        "measurement: private+blit 2048 images/s={private_rate:.1} (provisional target 1024/s)"
    );
    println!("measurement: shared+replaceRegion 2048 images/s={shared_rate:.1}");
    match owner.shutdown(Instant::now() + Duration::from_secs(3)) {
        ck_gpu_metal::StoreCleanup::Proven => ExitCode::SUCCESS,
        ck_gpu_metal::StoreCleanup::Unproven { reason } => {
            eprintln!("texture worker: shutdown unproven: {reason}");
            ExitCode::FAILURE
        }
    }
}

#[path = "textures/bindless_probe.rs"]
mod bindless_probe;
#[path = "textures/hook_interference.rs"]
mod hook_interference;
#[path = "textures/ledger_compat.rs"]
mod ledger_compat;
#[path = "textures/ledger_core.rs"]
mod ledger_core;
#[path = "textures/ledger_regressions.rs"]
mod ledger_regressions;
#[path = "textures/ledger_spill_and_cap.rs"]
mod ledger_spill_and_cap;
#[path = "textures/pixel_and_throughput.rs"]
mod pixel_and_throughput;
#[path = "textures/spare_ticket_maps.rs"]
mod spare_ticket_maps;
#[path = "textures/store_failure_and_shutdown.rs"]
mod store_failure_and_shutdown;
#[path = "textures/store_recovery_and_wakes.rs"]
mod store_recovery_and_wakes;
#[path = "textures/store_staging_and_caps.rs"]
mod store_staging_and_caps;

use bindless_probe::{verify_bindless_residency_ledger, verify_bindless_table_probe};
use hook_interference::verify_hooks_do_not_hold_other_completions;
use ledger_compat::{
    verify_ledger_compat_hold, verify_ledger_compat_slot_exhaustion,
    verify_ledger_separate_completion_and_retirement,
};
use ledger_core::{verify_ledger_failures, verify_revision_ledger};
use ledger_regressions::{
    verify_ledger_resolves_many_keys_linearly, verify_ledger_review_regressions,
};
use ledger_spill_and_cap::{
    SpillSchedule, check_table_probe, open_spill_worker, spill_check, verify_ledger_charge_cap,
};
use pixel_and_throughput::{
    measure_throughput, verify_panicking_payload_wake, verify_pixel_matrix,
};
use spare_ticket_maps::{
    verify_spare_limit_is_fixed_at_setup, verify_spare_oversized_map_is_not_kept,
    verify_spare_ticket_maps,
};
use store_failure_and_shutdown::verify_failure_paths;
use store_recovery_and_wakes::{
    run_fatal_case, verify_blocked_worker_recovery, verify_lost_completion_wake,
    verify_lost_ready_wake, verify_one_deadline, verify_room_wake_panic, verify_worker_panic,
};
use store_staging_and_caps::{
    verify_estimate_refusal_with_native_failure, verify_owner_commit_thread,
    verify_staging_formation_raw_payload_negative_control, verify_staging_progress,
    verify_staging_stop_wake, verify_window_and_batch_caps,
};

fn wait_ledger_prepared(
    context: &Arc<MetalContext>,
    ledger: &TextureLedger<u32>,
    key: u32,
    revision: u64,
    events: &mut Vec<LedgerEvent<u32>>,
) -> bool {
    const TIMEOUT: Duration = Duration::from_secs(5);
    const FOLLOWUP: Duration = Duration::from_secs(10);
    const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(250);
    const MAX_SNAPSHOTS: usize = 48;

    let wait_started = Instant::now();
    let until = wait_started + TIMEOUT;
    let mut next_snapshot = wait_started;
    let mut pump_count = 0_u64;
    let mut timeline = Vec::with_capacity(MAX_SNAPSHOTS);
    loop {
        ledger.pump(events);
        pump_count += 1;
        if !ledger_charges_conserved(&ledger.stats()) {
            eprintln!(
                "ledger charge conservation failed during upload completion: {:?}",
                ledger.stats()
            );
            return false;
        }
        if events.iter().any(|event| matches!(event, LedgerEvent::Prepared { key: found, revision: found_revision } if *found == key && *found_revision == revision)) {
            return true;
        }
        if Instant::now() >= until {
            let timeout_stats = ledger.stats();
            let timeout_unpolled = ledger.completion_arrived_unpolled();
            let timeout_events = events.clone();
            let timeout_live_objects = context.native_live_objects();
            eprintln!(
                "wait_ledger_prepared timeout: key={key}, revision={revision}, elapsed={:?}, pumps={pump_count}, completion_arrived_unpolled={timeout_unpolled}, stats={timeout_stats:?}, native_live_objects={timeout_live_objects:?}, events={timeout_events:?}, timeline={timeline:#?}",
                wait_started.elapsed()
            );

            // The original five-second wait remains a failure. This bounded follow-up only
            // records whether the late completion becomes observable; it cannot turn false into true.
            let followup_until = Instant::now() + FOLLOWUP;
            let mut next_followup_snapshot = Instant::now();
            while Instant::now() < followup_until {
                ledger.pump(events);
                pump_count += 1;
                let elapsed = wait_started.elapsed();
                if Instant::now() >= next_followup_snapshot {
                    let entry = format!(
                        "follow-up elapsed={elapsed:?} pumps={pump_count} completion_arrived_unpolled={} stats={:?} events={events:?}",
                        ledger.completion_arrived_unpolled(),
                        ledger.stats()
                    );
                    if timeline.len() == MAX_SNAPSHOTS {
                        timeline.remove(0);
                    }
                    timeline.push(entry);
                    next_followup_snapshot = Instant::now() + SNAPSHOT_INTERVAL;
                }
                if events.iter().any(|event| matches!(event, LedgerEvent::Prepared { key: found, revision: found_revision } if *found == key && *found_revision == revision)) {
                    break;
                }
                thread::yield_now();
            }
            eprintln!(
                "wait_ledger_prepared report-only follow-up: key={key}, revision={revision}, elapsed={:?}, pumps={pump_count}, completion_arrived_unpolled={}, stats={:?}, native_live_objects={:?}, events={events:?}, timeline={timeline:#?}; original wait remains failed",
                wait_started.elapsed(),
                ledger.completion_arrived_unpolled(),
                ledger.stats(),
                context.native_live_objects()
            );
            return false;
        }
        let now = Instant::now();
        if now >= next_snapshot {
            let entry = format!(
                "elapsed={:?} pumps={pump_count} completion_arrived_unpolled={} stats={:?} events={events:?}",
                wait_started.elapsed(),
                ledger.completion_arrived_unpolled(),
                ledger.stats()
            );
            if timeline.len() == MAX_SNAPSHOTS {
                timeline.remove(0);
            }
            timeline.push(entry);
            next_snapshot = now + SNAPSHOT_INTERVAL;
        }
        thread::yield_now();
    }
}

fn ledger_charges_conserved(stats: &ck_gpu_metal::LedgerStats) -> bool {
    stats.baseline_charges + stats.extra_revisions
        == stats.in_flight
            + stats.prepared
            + stats.committed_waiting_for_boundary
            + stats.active
            + stats.retired
}

fn begin_ledger_reader(
    ledger: &TextureLedger<u32>,
    key: u32,
    delay: Duration,
    error: bool,
) -> Result<
    (
        ck_gpu_metal::FrameCommandBuffer,
        ck_gpu_metal::FrameTicket<'_, u32>,
    ),
    String,
> {
    let ticket = ledger
        .begin_frame()
        .map_err(|error| format!("begin: {error:?}"))?;
    let texture = ticket
        .resolve(key)
        .ok_or_else(|| "no active revision".to_owned())?;
    let command = texture
        .test_reader(delay, error)
        .map_err(|error| error.to_string())?;
    drop(texture);
    Ok((command, ticket))
}

fn pixel_bytes(seed: u32, width: u32, height: u32) -> Vec<u8> {
    let len = usize::try_from(width * height * 4).expect("valid fixture size");
    let seed = seed.to_le_bytes()[0];
    (0..len)
        .map(|index| seed.wrapping_add(index.to_le_bytes()[0]))
        .collect()
}

/// Compares all six native live counts, excluding the two monotonic release-order diagnostics.
fn same_native_live_counts(
    left: ck_gpu_metal::NativeLiveObjects,
    right: ck_gpu_metal::NativeLiveObjects,
) -> bool {
    (
        left.contexts,
        left.textures,
        left.batches,
        left.frame_readers,
        left.residency_sets,
        left.residency_members,
    ) == (
        right.contexts,
        right.textures,
        right.batches,
        right.frame_readers,
        right.residency_sets,
        right.residency_members,
    )
}

fn main() -> ExitCode {
    if env::args().any(|arg| arg == WORKER) {
        return worker();
    }
    let current = match env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("supervisor: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut child = match Command::new(current)
        .arg(WORKER)
        .env("MTL_DEBUG_LAYER", "1")
        .env("MTL_SHADER_VALIDATION", "1")
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            eprintln!("supervisor: could not spawn worker: {error}");
            return ExitCode::FAILURE;
        }
    };
    let until = Instant::now() + DEADLINE;
    loop {
        match child.try_wait() {
            Ok(Some(status))
                if status.code() == Some(77)
                    && env::var("CK_REQUIRE_FULL_SPEC").as_deref() != Ok("1") =>
            {
                println!(
                    "skip: no Metal GPU available (set CK_REQUIRE_FULL_SPEC=1 to require one)"
                );
                return ExitCode::SUCCESS;
            }
            Ok(Some(status)) if status.success() => return ExitCode::SUCCESS,
            Ok(Some(status)) => {
                eprintln!("supervisor: worker exited with {status}");
                return ExitCode::FAILURE;
            }
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let reap_until = Instant::now() + Duration::from_secs(2);
                while Instant::now() < reap_until {
                    if child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                eprintln!("supervisor: worker exceeded {DEADLINE:?}");
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("supervisor: worker wait failed: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
}
