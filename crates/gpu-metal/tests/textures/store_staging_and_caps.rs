//! `TextureStore` owner-commit thread, window/batch caps, staging progress and estimate-refusal checks.

use super::{
    Arc, AtomicUsize, Completed, Condvar, Duration, Instant, MetalContext, Mutex, Ordering, Pixels,
    TextureLimits, TextureStore, TextureWakes, UploadItem, VERIFY_DEADLINE, pixel_bytes, thread,
};

pub(super) fn verify_owner_commit_thread(context: &Arc<MetalContext>) -> bool {
    let observed = Arc::new(Mutex::new(ck_gpu_metal::TestThreadObservation::default()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            thread_observer: Some(Arc::clone(&observed)),
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("owner commit thread: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 206_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![206; 4],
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
            eprintln!("owner commit thread: upload timed out");
            return false;
        }
        thread::yield_now();
    }
    let observation = observed
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let valid = observation.worker.is_some()
        && observation.commits == [thread::current().id()]
        && observation.commits.first() != observation.worker.as_ref();
    drop(observation);
    drop(completed);
    if !valid
        || !matches!(
            owner.shutdown(Instant::now() + Duration::from_secs(3)),
            ck_gpu_metal::StoreCleanup::Proven
        )
    {
        eprintln!("owner commit thread: native commit was not confined to the caller thread");
        return false;
    }
    true
}

pub(super) fn verify_window_and_batch_caps(context: &Arc<MetalContext>) -> bool {
    let limits = TextureLimits {
        max_prepared_images: 2,
        max_upload_images_per_batch: 1,
        max_upload_bytes_per_batch: 1 << 20,
        ..TextureLimits::default()
    };
    let (port, mut owner) =
        match TextureStore::start(Arc::clone(context), limits, TextureWakes::default()) {
            Ok(store) => store,
            Err(error) => {
                eprintln!("window caps: start failed: {error}");
                return false;
            }
        };
    for tag in [1_u32, 2] {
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
            eprintln!("window caps: admitted offer was refused");
            return false;
        }
    }
    let refused = match port.offer(UploadItem {
        tag: 3,
        width: 1,
        height: 1,
        pixels: Arc::new(Pixels {
            bytes: vec![3; 4],
            drops: None,
        }),
    }) {
        Ok(()) => {
            eprintln!("window caps: accepted beyond the prepared window");
            return false;
        }
        Err(ck_gpu_metal::Refused(item)) => item.tag == 3,
    };
    if !refused || port.room() != 0 {
        eprintln!("window caps: refusal did not return its item or report a full window");
        return false;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut results = Vec::new();
    while results.len() < 2 {
        owner.submit();
        owner.poll(&mut results);
        if Instant::now() >= until {
            eprintln!("window caps: timed out");
            return false;
        }
        thread::yield_now();
    }
    if results
        .iter()
        .any(|item| !matches!(item, Completed::Ready(_)))
    {
        eprintln!("window caps: an admitted upload failed");
        return false;
    }
    drop(results);
    let stats = owner.stats();
    if stats.images_per_batch_max > 1
        || stats.prepared_images_peak != 2
        || stats.staging_bytes_peak > limits.staging_bytes
        || port.room() != 2
    {
        eprintln!("window caps: observed batch or reservation counters exceeded their caps");
        return false;
    }
    if stats.texture_bytes_reserved != 0
        || stats.texture_bytes_measured != 0
        || stats.live_textures != 0
        || stats.staging_bytes != 0
    {
        eprintln!("window caps: resource charges did not return to zero");
        return false;
    }
    matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "the edge-limit, wait, and recovery sequence is one staging scenario"
)]
pub(super) fn verify_staging_progress(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let limits = TextureLimits {
        max_prepared_images: 10,
        max_upload_images_per_batch: 4,
        max_upload_bytes_per_batch: 64 << 20,
        staging_bytes: 128 << 20,
        ..TextureLimits::default()
    };
    let reservation = Arc::new(std::sync::atomic::AtomicU64::new(64 << 20));
    let worker_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        limits,
        TextureWakes::default(),
        TextureTestHooks {
            staging_reservation: Some(Arc::clone(&reservation)),
            block_worker: Some(Arc::clone(&worker_gate)),
            completion_delay: Duration::from_millis(350),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("staging progress: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 201_u32,
            width: 4096,
            height: 4096,
            pixels: Arc::new(Pixels {
                bytes: vec![0x5a; 64 << 20],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    for (tag, width, height) in [
        (202_u32, 1_u32, 1_u32),
        (203, 3, 5),
        (204, 5, 2),
        (205, 2, 7),
        (206, 7, 3),
        (207, 4, 4),
        (208, 1, 9),
    ] {
        if port
            .offer(UploadItem {
                tag,
                width,
                height,
                pixels: Arc::new(Pixels {
                    bytes: pixel_bytes(tag, width, height),
                    drops: None,
                }),
            })
            .is_err()
        {
            eprintln!("staging progress: small item refused");
            return false;
        }
    }
    let (mutex, changed) = &*worker_gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    let until = Instant::now() + VERIFY_DEADLINE;
    while !owner.submit() {
        if Instant::now() >= until {
            eprintln!("staging progress: first lease did not submit");
            return false;
        }
        thread::yield_now();
    }
    while owner.stats().staging_waits == 0 {
        if let Some(failure) = owner.take_failure() {
            eprintln!(
                "staging progress: store failed before room wait: {failure}; stats={:?}; native={:?}",
                owner.stats(),
                context.native_live_objects(),
            );
            return false;
        }
        if Instant::now() >= until {
            eprintln!(
                "staging progress: second lease never waited for room; stats={:?}; native={:?}",
                owner.stats(),
                context.native_live_objects(),
            );
            return false;
        }
        thread::yield_now();
    }
    let mut completed = Vec::new();
    while completed.is_empty() {
        owner.poll(&mut completed);
        if Instant::now() >= until {
            eprintln!("staging progress: delayed completion timed out");
            return false;
        }
        thread::yield_now();
    }
    // Keep the synthetic reservation until the second batch is actually prepared. If
    // completion failed to return its staging charge or notify the worker, this wait would
    // time out: clearing the reservation first would be a false negative control.
    while owner.stats().batches_prepared < 2 {
        if let Some(failure) = owner.take_failure() {
            eprintln!(
                "staging progress: store failed while waiting for the second batch: {failure}"
            );
            return false;
        }
        if Instant::now() >= until {
            eprintln!(
                "staging progress: completion did not wake the second batch with reservation held"
            );
            return false;
        }
        thread::yield_now();
    }
    reservation.store(0, Ordering::Release);
    owner.poll(&mut completed);
    while completed.len() < 8 {
        owner.submit();
        owner.poll(&mut completed);
        if Instant::now() >= until {
            eprintln!("staging progress: bounded waiter did not resume");
            return false;
        }
        thread::yield_now();
    }
    let stats = owner.stats();
    if completed
        .iter()
        .any(|item| !matches!(item, Completed::Ready(_)))
        || stats.batches_prepared != 3
        || stats.images_per_batch_max != 4
        || stats.staging_waits == 0
        || stats.staging_bytes_peak > limits.staging_bytes
    {
        eprintln!(
            "staging progress: assertions failed: completed={}, ready={}, batches={}, max_batch={}, waits={}, staged_peak={}, reservation={}",
            completed.len(),
            completed
                .iter()
                .filter(|item| matches!(item, Completed::Ready(_)))
                .count(),
            stats.batches_prepared,
            stats.images_per_batch_max,
            stats.staging_waits,
            stats.staging_bytes_peak,
            reservation.load(Ordering::Acquire),
        );
        return false;
    }
    drop(completed);
    matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    )
}

pub(super) fn verify_staging_formation_raw_payload_negative_control(
    context: &Arc<MetalContext>,
) -> bool {
    use ck_gpu_metal::TextureTestHooks;

    let limits = TextureLimits {
        max_prepared_images: 4,
        max_upload_images_per_batch: 2,
        max_upload_bytes_per_batch: 4 << 20,
        staging_bytes: 128 << 20,
        ..TextureLimits::default()
    };
    // Raw payload totals exactly 4 MiB, so raw-byte formation would admit both images.
    // The first image rounds to 4 MiB of staging; the next image and the batch's 16 KiB
    // granularity exceed the cap and must force two batches.
    let raw_payload = u64::from(1023_u32) * u64::from(1025_u32) * 4 + 4;
    if raw_payload != 4 << 20 {
        eprintln!("staging formation control: fixture raw payload is {raw_payload}, not 4 MiB");
        return false;
    }
    let worker_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        limits,
        TextureWakes::default(),
        TextureTestHooks {
            block_worker: Some(Arc::clone(&worker_gate)),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("staging formation control: start failed: {error}");
            return false;
        }
    };
    for (tag, width, height) in [(301_u32, 1023_u32, 1025_u32), (302, 1, 1)] {
        if port
            .offer(UploadItem {
                tag,
                width,
                height,
                pixels: Arc::new(Pixels {
                    bytes: pixel_bytes(tag, width, height),
                    drops: None,
                }),
            })
            .is_err()
        {
            eprintln!("staging formation control: item {tag} was refused");
            return false;
        }
    }
    let (mutex, changed) = &*worker_gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();

    let until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    while completed.len() < 2 {
        owner.submit();
        owner.poll(&mut completed);
        if Instant::now() >= until {
            eprintln!("staging formation control: timed out");
            return false;
        }
        thread::yield_now();
    }
    let stats = owner.stats();
    let tags: Vec<_> = completed
        .iter()
        .map(|item| match item {
            Completed::Ready(texture) => texture.tag,
            Completed::Failed { tag, .. } => *tag,
        })
        .collect();
    if tags != [301, 302]
        || completed
            .iter()
            .any(|item| !matches!(item, Completed::Ready(_)))
        || stats.batches_prepared != 2
        || stats.images_per_batch_max != 1
    {
        eprintln!(
            "staging formation control: raw-byte negative control failed: tags={tags:?}, batches={}, max_batch={}",
            stats.batches_prepared, stats.images_per_batch_max,
        );
        return false;
    }
    drop(completed);
    matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    )
}

pub(super) fn verify_staging_stop_wake(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let reservation = Arc::new(std::sync::atomic::AtomicU64::new(128 << 20));
    let room_port = Arc::new(Mutex::new(None::<ck_gpu_metal::UploadPort<u32>>));
    let room_hook_calls = Arc::new(AtomicUsize::new(0));
    let room_observed = Arc::new(AtomicUsize::new(usize::MAX));
    let hook_port = Arc::clone(&room_port);
    let hook_calls = Arc::clone(&room_hook_calls);
    let hook_room = Arc::clone(&room_observed);
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes {
            room: Some(Arc::new(move || {
                let port = hook_port
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref()
                    .cloned();
                if let Some(port) = port {
                    hook_room.store(port.room(), Ordering::SeqCst);
                    hook_calls.fetch_add(1, Ordering::SeqCst);
                }
            })),
            ..TextureWakes::default()
        },
        TextureTestHooks {
            staging_reservation: Some(reservation),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("staging stop: start failed: {error}");
            return false;
        }
    };
    *room_port
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(port.clone());
    if port
        .offer(UploadItem {
            tag: 205_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![205; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let until = Instant::now() + Duration::from_secs(3);
    while owner.stats().staging_waits == 0 {
        if Instant::now() >= until {
            eprintln!("staging stop: worker did not enter staging wait");
            return false;
        }
        thread::yield_now();
    }
    let room_before_stop = port.room();
    let proof = owner.prove(Instant::now() + Duration::from_secs(1));
    if !proof.is_complete() {
        eprintln!(
            "staging stop: worker did not finish its stop notification before the proof deadline"
        );
        // A missing unlock leaves the worker blocked inside the room callback. Keep the owner's
        // graph alive instead of blocking in Drop while the regression reports the bounded failure.
        std::mem::forget(owner);
        return false;
    }
    room_port
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    let mut completed = Vec::new();
    owner.poll(&mut completed);
    let stats = owner.stats();
    let shutdown = owner.shutdown(Instant::now() + Duration::from_secs(3));
    if !matches!(shutdown, ck_gpu_metal::StoreCleanup::Proven)
        || completed.len() != 1
        || !matches!(completed.first(), Some(Completed::Failed { .. }))
        || stats.staging_bytes != 0
        || stats.staging_waits == 0
        || room_hook_calls.load(Ordering::SeqCst) != 1
        || room_observed.load(Ordering::SeqCst) != room_before_stop + 1
    {
        eprintln!(
            "staging stop: stop notification or shutdown proof failed (room hooks={}, observed={}, expected={})",
            room_hook_calls.load(Ordering::SeqCst),
            room_observed.load(Ordering::SeqCst),
            room_before_stop + 1,
        );
        return false;
    }
    true
}

pub(super) fn verify_estimate_refusal_with_native_failure(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            max_prepared_images: 6,
            max_upload_images_per_batch: 3,
            texture_bytes: 64 << 20,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        TextureTestHooks {
            block_worker: Some(Arc::clone(&gate)),
            force_estimate_at: Some((2, 64 << 20)),
            fail_texture_allocation_at: Some(2),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("estimate refusal: start failed: {error}");
            return false;
        }
    };
    for tag in [211_u32, 212, 213] {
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
    }
    let (mutex, changed) = &*gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    while completed.len() < 3 {
        owner.submit();
        owner.poll(&mut completed);
        if Instant::now() >= until {
            eprintln!("estimate refusal: timed out");
            return false;
        }
        thread::yield_now();
    }
    let budget_reason = completed.iter().find_map(|item| match item {
        Completed::Failed { tag: 212, reason } => Some(reason),
        _ => None,
    });
    let native_reason = completed.iter().find_map(|item| match item {
        Completed::Failed { tag: 213, reason } => Some(reason),
        _ => None,
    });
    let ok = budget_reason.is_some_and(|reason| reason.contains("estimate"))
        && native_reason
            .is_some_and(|reason| reason.contains("Private Metal texture allocation failed"))
        && owner.take_failure().is_some()
        && matches!(
            owner.shutdown(Instant::now() + Duration::from_secs(3)),
            ck_gpu_metal::StoreCleanup::Proven
        );
    if !ok {
        eprintln!("estimate refusal: budget item lost its per-item reason during native failure");
    }
    ok
}
