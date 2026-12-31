//! CK-108: the loader pool, with real threads. No test sleeps for timing: it waits on observable state with a bounded
//! deadline and holds threads with latches at the points of the protocols. Each ends by closing the service, retiring
//! everything and asserting all three budgets are back to zero and that no value was dropped with a lock held.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use super::*;
use crate::pixels::CpuPixels;
use crate::registry::TextureKey;
use crate::service::AdmitError;
use crate::service::{Mode, ResourceService, ServiceWakes, Stage, StatusState};
use crate::testkit::{
    BOUND, Backend, Latch, MIB64, Scratch, Script, file_service, limits, reserved, state, status,
    teardown, wait_for_status, wait_until, write_png,
};
use crate::unwind::{Bomb, NON_STRING_PAYLOAD};

/// A headless service with `workers` loader threads' worth of limits and a `small.png` below its root.
fn rig(workers: u32, mode: Mode) -> (Scratch, ResourceService) {
    let scratch = Scratch::new();
    write_png(scratch.path(), "small.png", 2, 2, [7, 7, 7, 255]);
    let service = file_service(scratch.path(), mode, limits(workers, MIB64));
    (scratch, service)
}

fn cpu(service: &ResourceService) -> TextureKey {
    let reservation = service.reserve_pixels(2, 2).expect("reserved");
    let bytes = vec![255; reservation.byte_len()];
    let pixels = CpuPixels::straight_alpha(reservation, bytes).expect("the right length");
    service.create_from_pixels(pixels).expect("admitted")
}

fn replacement(service: &ResourceService) -> CpuPixels {
    let reservation = service.reserve_pixels(2, 2).expect("reserved");
    let bytes = vec![255; reservation.byte_len()];
    CpuPixels::straight_alpha(reservation, bytes).expect("the right length")
}

fn ready(state: StatusState) -> bool {
    matches!(state, StatusState::CpuReady | StatusState::Ready)
}

/// Closes the pool (everything finished in time) and the service's books.
fn end(mut pool: LoaderPool, service: &ResourceService, script: &Script) {
    script.open_all();
    let report = pool.shutdown(BOUND);
    assert!(report.unfinished.is_empty(), "{report:?}");
    assert!(report.loop_failures.is_empty(), "{report:?}");
    let _ = service.finish_teardown();
    teardown(service);
}

/// The three budgets, checked separately.
fn assert_zero_separately(service: &ResourceService) {
    let stats = service.stats();
    assert_eq!(stats.jobs.reserved, 0, "job slots");
    assert_eq!(stats.cpu_pixels.reserved, 0, "CPU bytes");
    assert_eq!(stats.metadata.reserved, 0, "metadata bytes");
}

/// Waits (bounded) until the job slots, the metadata and the CPU bytes are all back, and the registry has nothing
/// retiring: what the late completion's cleanup establishes, after the counter it publishes first.
fn wait_until_returned(service: &ResourceService) {
    wait_until("the late completion returned its budgets", || {
        let stats = service.stats();
        stats.jobs.reserved == 0
            && stats.cpu_pixels.reserved == 0
            && stats.metadata.reserved == 0
            && stats.registry.retiring == 0
    });
}

/// Waits (bounded) until every job slot and CPU reservation is back: a request that reads as ready or failed has
/// published its result, but its completion drops the pixel discards and its ticket afterwards.
fn wait_until_job_budgets_returned(service: &ResourceService) {
    wait_until("the completions returned their job slots and bytes", || {
        let stats = service.stats();
        stats.jobs.reserved == 0 && stats.cpu_pixels.reserved == 0
    });
}

/// Waits (bounded) until the job slots, the CPU bytes and the metadata charges are all back, after the teardown has
/// returned what the registry held: what is left is a detached completion's ticket, whose slot (the first field) goes
/// back before its metadata charge (the second), so a slot count of zero is not the end of its cleanup.
fn wait_until_budgets_zero(service: &ResourceService) {
    wait_until("the detached completion returned all its budgets", || {
        let stats = service.stats();
        stats.jobs.reserved == 0 && stats.cpu_pixels.reserved == 0 && stats.metadata.reserved == 0
    });
}

mod execution_and_budgets;
mod failures_and_shutdown;
