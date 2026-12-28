//! `TextureStore` blocked-worker recovery, worker/wake panics, lost wakes and deadline checks.

use super::{
    Arc, AtomicI32, AtomicUsize, Completed, Condvar, Duration, Instant, MetalContext, Mutex,
    Ordering, Pixels, TextureLimits, TextureStore, TextureWakes, UploadItem, VERIFY_DEADLINE,
    report_class_t_margin, same_native_live_counts, thread,
};

pub(super) fn verify_blocked_worker_recovery(context: &Arc<MetalContext>) -> bool {
    verify_blocked_idle_worker_recovery(context) && verify_blocked_native_worker_recovery(context)
}

fn verify_blocked_idle_worker_recovery(context: &Arc<MetalContext>) -> bool {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (mut owner, shared_gate) = match TextureStore::start_with_test_hooks::<u32>(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            block_worker: Some(Arc::clone(&gate)),
            ..ck_gpu_metal::TextureTestHooks::default()
        },
    ) {
        Ok((_port, owner)) => (owner, gate),
        Err(error) => {
            eprintln!("blocked worker: start failed: {error}");
            return false;
        }
    };
    let started = Instant::now();
    let first = owner.shutdown(started + Duration::from_millis(20));
    let elapsed = started.elapsed();
    report_class_t_margin(
        "blocked worker shutdown",
        elapsed,
        Duration::from_millis(150),
    );
    if !matches!(first, ck_gpu_metal::StoreCleanup::Unproven { .. })
        || elapsed > Duration::from_millis(150)
    {
        eprintln!("blocked worker: Unproven did not return within deadline plus 130 ms");
        return false;
    }
    let (mutex, changed) = &*shared_gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    if !matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    ) {
        eprintln!("blocked worker: later worker proof did not complete");
        return false;
    }
    true
}

fn verify_blocked_native_worker_recovery(context: &Arc<MetalContext>) -> bool {
    let baseline = context.native_live_objects();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            block_after_texture: Some(Arc::clone(&gate)),
            ..ck_gpu_metal::TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("blocked native worker: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 82_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![82; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let until = Instant::now() + Duration::from_secs(3);
    while context.native_live_objects().textures == baseline.textures && Instant::now() < until {
        thread::yield_now();
    }
    let retained = context.native_live_objects();
    if retained.textures != baseline.textures + 1
        || retained.batches != baseline.batches + 1
        || !matches!(
            owner.shutdown(Instant::now() + Duration::from_millis(20)),
            ck_gpu_metal::StoreCleanup::Unproven { .. }
        )
        || context.native_live_objects() != retained
    {
        eprintln!("blocked native worker: timeout did not retain the in-preparation graph");
        return false;
    }
    let (mutex, changed) = &*gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    if !matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    ) || !same_native_live_counts(context.native_live_objects(), baseline)
    {
        eprintln!("blocked native worker: later proof did not release retained graph");
        return false;
    }
    true
}

pub(super) fn verify_worker_panic(context: &Arc<MetalContext>) -> bool {
    for (after_batch, after_texture, payload_panics) in [
        (true, false, false),
        (false, true, false),
        (false, true, true),
    ] {
        let baseline = context.native_live_objects();
        let (port, mut owner) = match TextureStore::start_with_test_hooks(
            Arc::clone(context),
            TextureLimits::default(),
            TextureWakes::default(),
            ck_gpu_metal::TextureTestHooks {
                panic_worker_after_batch: after_batch,
                panic_worker_after_texture: after_texture,
                panic_worker_payload_drop_panics: payload_panics,
                ..ck_gpu_metal::TextureTestHooks::default()
            },
        ) {
            Ok(store) => store,
            Err(error) => {
                eprintln!("worker panic: start failed: {error}");
                return false;
            }
        };
        if port
            .offer(UploadItem {
                tag: 81_u32,
                width: 1,
                height: 1,
                pixels: Arc::new(Pixels {
                    bytes: vec![81; 4],
                    drops: None,
                }),
            })
            .is_err()
        {
            return false;
        }
        let until = Instant::now() + Duration::from_secs(3);
        while owner.take_failure().is_none() {
            if Instant::now() >= until {
                eprintln!("worker panic: fault hook did not run");
                return false;
            }
            thread::yield_now();
        }
        let retained = context.native_live_objects();
        let expected_textures = baseline.textures + u64::from(after_texture);
        if retained.textures != expected_textures || retained.batches != baseline.batches + 1 {
            eprintln!("worker panic: in-preparation native holders were not retained");
            return false;
        }
        match owner.shutdown(Instant::now() + Duration::from_secs(3)) {
            ck_gpu_metal::StoreCleanup::Unproven { reason }
                if reason.contains("test upload worker panic")
                    && context.native_live_objects() == retained => {}
            result => {
                eprintln!("worker panic: expected retained unproven state, got {result:?}");
                return false;
            }
        }
    }
    true
}

#[expect(
    clippy::too_many_lines,
    reason = "the lost-wake handshake and independent recovery form one scenario"
)]
pub(super) fn verify_lost_ready_wake(context: &Arc<MetalContext>) -> bool {
    let drops = Arc::new(AtomicUsize::new(0));
    let wakes = TextureWakes::default();
    let (port, owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        wakes,
        ck_gpu_metal::TextureTestHooks {
            completion_delay: Duration::from_millis(200),
            panic_wake_ready: true,
            ..ck_gpu_metal::TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("wake panic: start failed: {error}");
            return false;
        }
    };
    let entered = Arc::new((Mutex::new(false), Condvar::new()));
    let (sender, receiver) = std::sync::mpsc::channel();
    let worker_entered = Arc::clone(&entered);
    let worker_drops = Arc::clone(&drops);
    let owner_thread = thread::spawn(move || {
        let mut owner = owner;
        let mut completed = Vec::new();
        owner.submit();
        owner.poll(&mut completed);
        let (lock, changed) = &*worker_entered;
        let mut idle = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *idle = true;
        changed.notify_one();
        let (idle, wait) = changed
            .wait_timeout(idle, Duration::from_millis(250))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(idle);
        if !wait.timed_out() {
            let _ = sender.send(Err(
                "the lost wake unexpectedly released the idle owner".to_owned()
            ));
            return;
        }
        let deadline = Instant::now() + VERIFY_DEADLINE;
        while completed.is_empty() {
            owner.submit();
            owner.poll(&mut completed);
            if Instant::now() >= deadline {
                let _ = sender.send(Err(
                    "independent polling did not recover the batch".to_owned()
                ));
                return;
            }
            thread::yield_now();
        }
        if worker_drops.load(Ordering::SeqCst) != 1 {
            let _ = sender.send(Err(
                "pre-completion source drop was not observed exactly once".to_owned(),
            ));
            return;
        }
        drop(completed);
        let cleanup = owner.shutdown(Instant::now() + Duration::from_secs(3));
        if !matches!(cleanup, ck_gpu_metal::StoreCleanup::Proven) {
            let _ = sender.send(Err(
                "shutdown after independent polling was unproven".to_owned()
            ));
            return;
        }
        if owner.stats().wake_panics != 1 {
            let _ = sender.send(Err(
                "panic was not contained and counted after shutdown".to_owned()
            ));
            return;
        }
        let _ = sender.send(Ok(()));
    });
    let (lock, changed) = &*entered;
    let mut idle = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while !*idle {
        let (next, timeout) = changed
            .wait_timeout(idle, Duration::from_secs(3))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        idle = next;
        if timeout.timed_out() && !*idle {
            eprintln!("wake panic: owner did not reach its idle boundary");
            return false;
        }
    }
    drop(idle);
    if port
        .offer(UploadItem {
            tag: 71_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![7; 4],
                drops: Some(Arc::clone(&drops)),
            }),
        })
        .is_err()
    {
        return false;
    }
    let drop_until = Instant::now() + Duration::from_secs(3);
    while drops.load(Ordering::SeqCst) == 0 && Instant::now() < drop_until {
        thread::yield_now();
    }
    let source_dropped_while_owner_idle = drops.load(Ordering::SeqCst) == 1;
    let result = receiver.recv_timeout(Duration::from_secs(5));
    owner_thread.join().is_ok() && source_dropped_while_owner_idle && matches!(result, Ok(Ok(())))
}

pub(super) fn verify_room_wake_panic(context: &Arc<MetalContext>) -> bool {
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            panic_wake_room: true,
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("room wake panic: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 221_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![221; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    while completed.is_empty() {
        owner.submit();
        owner.poll(&mut completed);
        if Instant::now() >= until {
            eprintln!("room wake panic: upload did not complete");
            return false;
        }
        thread::yield_now();
    }
    let ok = owner.stats().wake_panics == 1
        && port.room() == TextureLimits::default().max_prepared_images
        && matches!(
            owner.shutdown(Instant::now() + Duration::from_secs(3)),
            ck_gpu_metal::StoreCleanup::Proven
        );
    if !ok {
        eprintln!("room wake panic: panic escaped, was uncounted, or altered room state");
    }
    ok
}

#[expect(
    clippy::too_many_lines,
    reason = "the gated lost-wake control and corrected bounded observation share one ordered test"
)]
pub(super) fn verify_lost_completion_wake(context: &Arc<MetalContext>) -> bool {
    let completion_gate = Arc::new(AtomicI32::new(0));
    let (port, owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            error_completion: true,
            completion_gate: Some(Arc::clone(&completion_gate)),
            panic_wake_completed: true,
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("lost completion wake: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 222_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![222; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    // 1 = old observation is waiting; 2 = the corrected bounded observation has started.
    let entered = Arc::new((Mutex::new(0_u8), Condvar::new()));
    let thread_entered = Arc::clone(&entered);
    let thread_gate = Arc::clone(&completion_gate);
    let owner_gate = Arc::clone(&thread_gate);
    let (sender, receiver) = std::sync::mpsc::channel();
    let owner_thread = thread::spawn(move || {
        let mut owner = owner;
        let until = Instant::now() + Duration::from_secs(3);
        while !owner.submit() {
            if Instant::now() >= until {
                let _ = sender.send(Err("batch did not submit".to_owned()));
                return;
            }
            thread::yield_now();
        }
        let mut completed = Vec::new();
        owner.poll(&mut completed);
        let (mutex, changed) = &*thread_entered;
        let mut idle = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *idle = 1;
        changed.notify_one();
        let (idle, wait) = changed
            .wait_timeout(idle, Duration::from_millis(250))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(idle);
        let control_saw_unpublished = wait.timed_out()
            && owner_gate.load(Ordering::Acquire) == 0
            && !owner.completion_arrived_unpolled();
        if !control_saw_unpublished {
            let _ = sender.send(Err(
                "completion gate did not hold the event through the old observation".to_owned(),
            ));
            return;
        }
        let completion_until = Instant::now() + Duration::from_secs(5);
        let mut announced_wait = false;
        loop {
            if owner.completion_arrived_unpolled() {
                break;
            }
            if !announced_wait {
                // Announce from inside the corrected bounded observation, after its first
                // unpublished read, so the control cannot open the gate before the wait begins.
                let mut phase = mutex
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *phase = 2;
                changed.notify_one();
                drop(phase);
                announced_wait = true;
            }
            if Instant::now() >= completion_until {
                break;
            }
            thread::yield_now();
        }
        if !owner.completion_arrived_unpolled() {
            let _ = sender.send(Err("bounded completion observation timed out".to_owned()));
            return;
        }
        owner.poll(&mut completed);
        let wake_until = Instant::now() + Duration::from_secs(1);
        while owner.stats().wake_panics != 1 && Instant::now() < wake_until {
            thread::yield_now();
        }
        let valid = completed
            .iter()
            .any(|item| matches!(item, Completed::Failed { tag: 222, .. }))
            && owner.take_failure().is_some()
            && owner.stats().wake_panics == 1;
        let cleanup = owner.shutdown(Instant::now() + Duration::from_secs(3));
        let _ = sender.send(
            if valid && matches!(cleanup, ck_gpu_metal::StoreCleanup::Proven) {
                Ok(())
            } else {
                Err("independent poll did not observe contained completion failure".to_owned())
            },
        );
    });
    let (mutex, changed) = &*entered;
    let mut idle = mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while *idle < 2 {
        let (next, timeout) = changed
            .wait_timeout(idle, Duration::from_secs(3))
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        idle = next;
        if timeout.timed_out() && *idle < 2 {
            eprintln!("lost completion wake: corrected bounded observation never started");
            return false;
        }
    }
    drop(idle);
    thread_gate.store(1, Ordering::Release);
    let result = receiver.recv_timeout(Duration::from_secs(5));
    eprintln!("lost completion wake: owner result before join: {result:?}");
    owner_thread.join().is_ok() && matches!(result, Ok(Ok(())))
}

pub(super) fn verify_one_deadline(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let baseline = context.native_live_objects();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            max_prepared_images: 4,
            max_upload_images_per_batch: 1,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        TextureTestHooks {
            completion_delay: Duration::from_millis(600),
            block_after_texture: Some(Arc::clone(&gate)),
            block_after_texture_at: Some(2),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("single deadline: start failed: {error}");
            return false;
        }
    };
    for tag in [231_u32, 232] {
        if port
            .offer(UploadItem {
                tag,
                width: 1,
                height: 1,
                pixels: Arc::new(Pixels {
                    bytes: vec![tag.to_le_bytes()[0]; 4],
                    drops: None,
                }),
            })
            .is_err()
        {
            return false;
        }
        if tag == 231 {
            let until = Instant::now() + Duration::from_secs(3);
            while !owner.submit() {
                if Instant::now() >= until {
                    eprintln!("single deadline: first upload did not submit");
                    return false;
                }
                thread::yield_now();
            }
        } else {
            let until = Instant::now() + Duration::from_secs(3);
            while context.native_live_objects().textures < baseline.textures + 2
                && Instant::now() < until
            {
                thread::yield_now();
            }
        }
    }
    let release_gate = Arc::clone(&gate);
    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(350));
        let (mutex, changed) = &*release_gate;
        *mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        changed.notify_all();
    });
    let started = Instant::now();
    let result = owner.shutdown(started + Duration::from_millis(500));
    let elapsed = started.elapsed();
    report_class_t_margin(
        "single-deadline shutdown",
        elapsed,
        Duration::from_millis(560),
    );
    let _ = releaser.join();
    if !matches!(result, ck_gpu_metal::StoreCleanup::Unproven { .. })
        || elapsed > Duration::from_millis(560)
        || context.native_live_objects() == baseline
    {
        eprintln!(
            "single deadline: shutdown restarted its budget or released an outstanding graph"
        );
        return false;
    }
    if !matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    ) || !same_native_live_counts(context.native_live_objects(), baseline)
    {
        eprintln!("single deadline: later proof did not recover after completion");
        return false;
    }
    true
}

pub(super) fn run_fatal_case(
    context: &Arc<MetalContext>,
    name: &str,
    hooks: ck_gpu_metal::TextureTestHooks,
    wakes: TextureWakes,
) -> bool {
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        wakes,
        hooks,
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("{name}: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 61_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![61; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        eprintln!("{name}: offer refused");
        return false;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    while completed.is_empty() {
        owner.submit();
        owner.poll(&mut completed);
        if Instant::now() >= until {
            eprintln!("{name}: timed out");
            return false;
        }
        thread::yield_now();
    }
    if owner.take_failure().is_none() || owner.take_failure().is_some() {
        eprintln!("{name}: failure was not latched exactly once");
        return false;
    }
    if name.contains("lost wake") {
        let until = Instant::now() + Duration::from_secs(1);
        while owner.stats().wake_panics == 0 && Instant::now() < until {
            thread::yield_now();
        }
        if owner.stats().wake_panics != 1 {
            eprintln!("{name}: contained wake panic was not counted");
            return false;
        }
    }
    if !completed
        .iter()
        .all(|item| matches!(item, Completed::Failed { .. }))
    {
        eprintln!("{name}: failed batch produced a ready texture");
        return false;
    }
    if port
        .offer(UploadItem {
            tag: 62_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![62; 4],
                drops: None,
            }),
        })
        .is_ok()
    {
        eprintln!("{name}: accepted an offer after fatal failure");
        return false;
    }
    if !matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    ) {
        eprintln!("{name}: shutdown proof failed");
        return false;
    }
    true
}
