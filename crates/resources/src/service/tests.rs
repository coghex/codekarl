//! CK-107: the resource service, stepped by hand. The tests follow the transition table of the specification (T1 to
//! T19); the doc comment of each names its rows. Every test ends by closing the service, retiring everything and asserting
//! all three budgets are back to zero reserved, and that no value was dropped with a lock of this crate held.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::convert::premultiply;
use crate::lockdebug;

const BOUND: Duration = Duration::from_secs(10);

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < BOUND, "gave up waiting for {what}");
        thread::yield_now();
    }
}

fn limits(max_textures: u32, max_pending_jobs: u32) -> ResourceLimits {
    ResourceLimits {
        max_textures,
        max_pending_jobs,
        ..ResourceLimits::DEFAULT
    }
}

fn service(mode: Mode) -> ResourceService {
    ResourceService::new(ResourceLimits::DEFAULT, mode).expect("a service")
}

fn small(max_textures: u32, max_pending_jobs: u32, mode: Mode) -> ResourceService {
    ResourceService::new(limits(max_textures, max_pending_jobs), mode).expect("a service")
}

/// A straight-alpha, fully opaque `width` x `height` source.
fn opaque(service: &ResourceService, width: u32, height: u32) -> CpuPixels {
    let reservation = service.reserve_pixels(width, height).expect("reserved");
    let bytes = vec![255; reservation.byte_len()];
    CpuPixels::straight_alpha(reservation, bytes).expect("the right length")
}

/// A source whose bytes are all `value`.
fn filled(service: &ResourceService, width: u32, height: u32, value: u8) -> CpuPixels {
    let reservation = service.reserve_pixels(width, height).expect("reserved");
    let bytes = vec![value; reservation.byte_len()];
    CpuPixels::premultiplied(reservation, bytes).expect("the right length")
}

fn create(service: &ResourceService) -> TextureKey {
    service
        .create_from_pixels(opaque(service, 2, 2))
        .expect("admitted")
}

fn replace(service: &ResourceService, key: TextureKey) -> u64 {
    service
        .replace_pixels(key, opaque(service, 2, 2))
        .expect("admitted")
}

/// Takes the next job, runs it on this thread and completes it.
fn step(service: &ResourceService) -> Option<(TextureKey, u64)> {
    let job = service.take_job()?;
    let named = (job.key(), job.revision());
    service.complete(job.run());
    Some(named)
}

fn uploads(service: &ResourceService) -> Vec<UploadRequest> {
    let mut out = Vec::new();
    service.take_uploads(&mut out, usize::MAX);
    out
}

fn status(service: &ResourceService, key: TextureKey) -> TextureStatus {
    service.status(key).expect("a status")
}

/// The fake backend, in one call: takes what is waiting, commits it and acknowledges it. Returns the `Arc`s it kept.
fn backend_adopts(service: &ResourceService) -> Vec<Arc<PixelRevision>> {
    let mut kept = Vec::new();
    for upload in uploads(service) {
        if service.try_commit(upload.key, upload.revision) == CommitOutcome::Committed {
            service.adopted(upload.key, upload.revision);
        }
        kept.push(upload.pixels);
    }
    kept
}

fn reserved(service: &ResourceService) -> [u64; 3] {
    let stats = service.stats();
    [
        stats.jobs.reserved,
        stats.cpu_pixels.reserved,
        stats.metadata.reserved,
    ]
}

/// Closes, retires everything (running every job, retiring through the fake backend) and asserts the budgets are zero and
/// that no value was dropped with a lock held.
fn teardown(service: &ResourceService) {
    service.close();
    for _ in 0..8 {
        while step(service).is_some() {}
        let mut keys = Vec::new();
        service.take_retirements(&mut keys, usize::MAX);
        for key in keys {
            service.retired(key);
        }
        let _ = service.maintain(usize::MAX);
    }
    assert_eq!(reserved(service), [0, 0, 0], "{:?}", service.stats());
    assert_eq!(
        lockdebug::violations(),
        0,
        "a value was dropped with a lock held"
    );
}

/// Runs `maintain` and the fake backend's retirements until `wanted` resources have finished, in at most 50 rounds (a
/// regression fails the test instead of hanging it).
fn retire_until(service: &ResourceService, wanted: usize) {
    let mut finished = 0;
    for _ in 0..50 {
        finished += service.maintain(8).finished;
        let mut keys = Vec::new();
        service.take_retirements(&mut keys, 8);
        for key in keys {
            service.retired(key);
        }
        if finished >= wanted {
            return;
        }
    }
    panic!("only {finished} of {wanted} retirements finished");
}

/// Counts wake calls, and notes whether a lock was held when one ran.
#[derive(Clone, Default)]
struct Calls {
    jobs: Arc<AtomicUsize>,
    uploads: Arc<AtomicUsize>,
    retirements: Arc<AtomicUsize>,
    under_lock: Arc<AtomicUsize>,
}

impl Calls {
    fn wakes(&self) -> ServiceWakes {
        let make = |count: &Arc<AtomicUsize>| -> ServiceWake {
            let (count, under_lock) = (Arc::clone(count), Arc::clone(&self.under_lock));
            Arc::new(move || {
                if lockdebug::held() {
                    under_lock.fetch_add(1, Ordering::SeqCst);
                }
                count.fetch_add(1, Ordering::SeqCst);
            })
        };
        ServiceWakes {
            jobs: Some(make(&self.jobs)),
            uploads: Some(make(&self.uploads)),
            retirements: Some(make(&self.retirements)),
        }
    }

    fn service(&self, mode: Mode) -> ResourceService {
        ResourceService::with_wakes(ResourceLimits::DEFAULT, mode, self.wakes()).expect("a service")
    }

    fn counts(&self) -> [usize; 3] {
        [
            self.jobs.load(Ordering::SeqCst),
            self.uploads.load(Ordering::SeqCst),
            self.retirements.load(Ordering::SeqCst),
        ]
    }
}

mod jobs_and_uploads;
mod pixels_and_admission;
mod retirement_and_close;
mod wakes_and_scheduling;
