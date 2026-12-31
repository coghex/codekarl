//! CK-108: the CPU reservation of a file job, the deferred queue and the capacity-change handshake (`docs/scene-design.md`
//! §7.3), with real loader threads held at the points of the protocol by latches.
//!
//! The rig: a 64 MiB CPU budget; *holders* are Rust resources whose finished revisions the fake backend keeps (their
//! bytes are in transit and return when the backend drops them); *files* are 4096 x 2048 images, 32 MiB decoded. A file
//! is refused while the holders leave less than 32 MiB free.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use std::thread;

use super::*;
use crate::loaders::LoaderPool;
use crate::testkit::{
    BOUND, Backend, Latch, MIB64, Scratch, Script, file_service, limits, state, status, step,
    teardown, wait_for_status, wait_until, wait_until_described, write_png,
};

const WIDTH: u32 = 4096;
const FILE_HEIGHT: u32 = 2048;
const MIB: u64 = 1024 * 1024;

struct Rig {
    service: ResourceService,
    script: Script,
    fake: Arc<Mutex<Backend>>,
    holders: Vec<TextureKey>,
    pool: Option<LoaderPool>,
    _scratch: Scratch,
}

impl Rig {
    /// A backend-mode service with `workers` loader threads (not started), three 32 MiB files `f1.png` to `f3.png`, a
    /// tiny `small.png`, and one holder per entry of `holders` (the height in rows of a 4096-wide image: 1024 rows are
    /// 16 MiB).
    fn new(workers: u32, holders: &[u32]) -> Self {
        let scratch = Scratch::new();
        for (index, colour) in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
            .into_iter()
            .enumerate()
        {
            write_png(
                scratch.path(),
                &format!("f{}.png", index + 1),
                WIDTH,
                FILE_HEIGHT,
                colour,
            );
        }
        write_png(scratch.path(), "small.png", 2, 2, [9, 9, 9, 255]);
        let service = file_service(scratch.path(), Mode::Backend, limits(workers, MIB64));
        let mut rig = Self {
            service,
            script: Script::default(),
            fake: Arc::new(Mutex::new(Backend::default())),
            holders: Vec::new(),
            pool: None,
            _scratch: scratch,
        };
        rig.script.install(&rig.service);
        for rows in holders {
            let key = rig.holder(*rows);
            rig.holders.push(key);
        }
        rig
    }

    /// A Rust resource of `rows` rows whose finished revision the fake backend keeps.
    fn holder(&self, rows: u32) -> TextureKey {
        let reservation = self.service.reserve_pixels(WIDTH, rows).expect("reserved");
        let bytes = vec![0; reservation.byte_len()];
        let pixels = CpuPixels::premultiplied(reservation, bytes).expect("the right length");
        let key = self.service.create_from_pixels(pixels).expect("admitted");
        step(&self.service).expect("the holder's job");
        self.backend().take_all(&self.service);
        key
    }

    fn backend(&self) -> MutexGuard<'_, Backend> {
        self.fake.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The fake backend drops the revision of `key`: its bytes return.
    fn release(&self, key: TextureKey) {
        assert_eq!(self.backend().release(key), 1, "the backend held it");
    }

    fn start(&mut self) {
        self.pool = Some(LoaderPool::start(self.service.clone()).expect("a pool"));
    }

    fn load(&self, name: &str) -> TextureKey {
        self.service.load(name).expect("admitted")
    }

    /// A tiny CPU resource, and waits until its job has run (a loader has evaluated the queues meanwhile).
    fn cpu_job_runs(&self) -> TextureKey {
        let key = self.cpu_job();
        wait_for_cpu_job_runs(&self.service, &self.script, key);
        key
    }

    fn cpu_job(&self) -> TextureKey {
        let reservation = self.service.reserve_pixels(2, 2).expect("reserved");
        let bytes = vec![255; reservation.byte_len()];
        let pixels = CpuPixels::straight_alpha(reservation, bytes).expect("the right length");
        self.service.create_from_pixels(pixels).expect("admitted")
    }

    fn deferred_keys(&self) -> Vec<TextureKey> {
        self.service.deferred().iter().map(|d| d.0).collect()
    }

    /// Loads `f1.png` to `f3.png`, starts the pool (three workers) and brings the three jobs to the deferred queue by
    /// the *refusals in the order 2, 3, 1* of the specification, each held before its reservation attempt until told.
    fn defer_three(&mut self) -> Vec<TextureKey> {
        let files: Vec<TextureKey> = (1..=3).map(|n| self.load(&format!("f{n}.png"))).collect();
        let holds: Vec<Latch> = files
            .iter()
            .map(|key| self.script.hold(Stage::BeforeAttempt, Some(*key)))
            .collect();
        self.start();
        for key in &files {
            self.script.wait_for(Stage::BeforeAttempt, Some(*key), 1);
        }
        for (order, index) in [1_usize, 2, 0].into_iter().enumerate() {
            holds[index].open();
            wait_until("the job joined the deferred queue", || {
                self.service.deferred().len() == order + 1
            });
        }
        files
    }

    fn finish(mut self) {
        self.script.open_all();
        if let Some(mut pool) = self.pool.take() {
            let report = pool.shutdown(BOUND);
            assert!(report.unfinished.is_empty(), "{report:?}");
        }
        self.backend().release_all();
        teardown(&self.service);
    }
}

impl Rig {
    /// After job 1 ran and jobs 2 and 3 stay deferred: the next two returns, each with the retry it triggers held at its
    /// attempt across the release (both capacity events of the release land while the retry is in flight), so the job after
    /// it is tried at once with the epoch final: job 2 runs and job 3 is tried at once and stays deferred; then job 3 runs.
    /// A late file job (`extra`) waits for admission to reopen and runs. Ends with every job at its one revision.
    fn release_the_rest(&mut self, files: &[TextureKey], extra: Option<TextureKey>) {
        // The next return: job 1's revision goes to the backend and is dropped.
        self.backend().take_all(&self.service);
        let tried = self.script.count(Stage::BeforeAttempt, Some(files[1]));
        let retry = self.script.hold(Stage::BeforeAttempt, Some(files[1]));
        self.release(files[0]);
        self.script
            .wait_for(Stage::BeforeAttempt, Some(files[1]), tried + 1);
        retry.open();
        wait_for_status(&self.service, files[1], "job 2 ran", |s| {
            s.state == StatusState::Uploading || s.state == StatusState::Ready
        });
        wait_until_described(
            "job 3 was tried at once and stays deferred",
            || {
                self.service
                    .deferred()
                    .iter()
                    .map(|d| d.0)
                    .collect::<Vec<_>>()
                    == vec![files[2]]
                    && self.script.count(Stage::BeforeAttempt, Some(files[2])) == 2
            },
            || describe_deferrals(self, files),
        );
        self.backend().take_all(&self.service);
        self.release(files[1]);
        wait_for_status(&self.service, files[2], "job 3 ran", |s| {
            s.state == StatusState::Uploading || s.state == StatusState::Ready
        });
        wait_until("file admission reopened", || {
            self.service.deferred().is_empty() && !self.service.retry_state().0
        });
        if let Some(extra) = extra {
            wait_for_status(&self.service, extra, "the late file job ran", |s| {
                s.state == StatusState::Uploading || s.state == StatusState::Ready
            });
        }
        for key in files {
            let now = status(&self.service, *key);
            assert_eq!(
                (now.requested, now.error),
                (1, None),
                "each ran to its one revision"
            );
        }
        assert!(
            !self.service.retry_state().1,
            "the deferral flag is clear when the queue is empty"
        );
    }
}

fn wait_for_cpu_job_runs(service: &ResourceService, script: &Script, key: TextureKey) {
    wait_for_status(service, key, "the CPU job ran", |s| {
        s.state == StatusState::Uploading
    });
    script.wait_for(Stage::Completed, Some(key), 1);
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.script.open_all();
    }
}

/// The state a failed wait of the concurrent test leaves, which decides between a test race (a count above what the test
/// expects, the queue in its expected order) and a defect in the deferral path (a job never re-examined, the queue wrong):
/// the deferred queue as (key, take sequence, recorded epoch), each file's `BeforeAttempt` count, the capacity epoch and
/// the retry state (a retry in flight, the deferral flag).
fn describe_deferrals(rig: &Rig, files: &[TextureKey]) -> String {
    let queue: Vec<_> = rig
        .service
        .deferred()
        .iter()
        .map(|d| (d.0, d.2, d.3))
        .collect();
    let counts: Vec<usize> = files
        .iter()
        .map(|key| rig.script.count(Stage::BeforeAttempt, Some(*key)))
        .collect();
    format!(
        "deferred (key, take sequence, recorded epoch) {queue:?}; jobs 1, 2, 3 are {files:?}; BeforeAttempt counts {counts:?}; capacity epoch {}; retry state (retrying, deferral flag) {:?}",
        rig.service.capacity_epoch(),
        rig.service.retry_state()
    )
}

mod handshake_and_retire;
mod retry_and_queue;
