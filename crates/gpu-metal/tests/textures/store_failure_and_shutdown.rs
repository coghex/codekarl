//! `TextureStore` failure-path matrix, oversized-batch isolation, and shutdown-proof verification.

use super::{
    Arc, AtomicI32, AtomicUsize, Completed, Condvar, Duration, Instant, MetalContext, Mutex,
    Ordering, Pixels, TextureLimits, TextureStore, TextureWakes, UploadItem, VERIFY_DEADLINE,
    open_spill_worker, run_fatal_case, same_native_live_counts, thread,
    verify_blocked_worker_recovery, verify_estimate_refusal_with_native_failure,
    verify_lost_completion_wake, verify_lost_ready_wake, verify_one_deadline,
    verify_owner_commit_thread, verify_panicking_payload_wake, verify_room_wake_panic,
    verify_staging_formation_raw_payload_negative_control, verify_staging_progress,
    verify_staging_stop_wake, verify_window_and_batch_caps, verify_worker_panic,
};

#[expect(
    clippy::too_many_lines,
    reason = "the fault and recovery matrix is easier to audit in execution order"
)]
pub(super) fn verify_failure_paths(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;

    if !verify_window_and_batch_caps(context) {
        return false;
    }
    if !verify_staging_formation_raw_payload_negative_control(context)
        || !verify_staging_progress(context)
        || !verify_staging_stop_wake(context)
    {
        return false;
    }
    if !verify_oversized_image_is_alone(context) {
        return false;
    }
    if !verify_closed_envelope_proof(context) {
        return false;
    }

    for (name, hooks) in [
        (
            "nil staging",
            TextureTestHooks {
                nil_staging: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "nil command",
            TextureTestHooks {
                nil_command: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "nil encoder",
            TextureTestHooks {
                nil_encoder: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "nil texture",
            TextureTestHooks {
                fail_texture_allocation_at: Some(1),
                ..TextureTestHooks::default()
            },
        ),
        (
            "commit",
            TextureTestHooks {
                fail_commit: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "completion",
            TextureTestHooks {
                error_completion: true,
                ..TextureTestHooks::default()
            },
        ),
    ] {
        if !run_fatal_case(context, name, hooks, TextureWakes::default()) {
            return false;
        }
    }

    if !verify_failure_while_prior_batch_is_submitted(context) {
        return false;
    }
    if !verify_owner_commit_thread(context) {
        return false;
    }
    if !verify_estimate_refusal_with_native_failure(context) {
        return false;
    }

    if !verify_blocked_worker_recovery(context) || !verify_worker_panic(context) {
        return false;
    }

    if !run_fatal_case(
        context,
        "error completion with lost wake",
        TextureTestHooks {
            error_completion: true,
            panic_wake_completed: true,
            ..TextureTestHooks::default()
        },
        TextureWakes::default(),
    ) {
        return false;
    }
    if !verify_lost_completion_wake(context) {
        return false;
    }

    if !verify_delayed_shutdown_incomplete_proof(context)
        || !verify_incomplete_shutdown_proof_control(context)
        || !verify_shutdown_gate_release_after_proof_enters(context)
    {
        return false;
    }

    let native_baseline = context.native_live_objects();
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            texture_bytes: 64 << 20,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        TextureTestHooks {
            force_measured_size: Some((64 << 20) + 1),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("measured budget refusal: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 63_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![63; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut result = Vec::new();
    while result.is_empty() {
        owner.submit();
        owner.poll(&mut result);
        if Instant::now() >= until {
            eprintln!("measured budget refusal: timed out");
            return false;
        }
        thread::yield_now();
    }
    if !matches!(result.pop(), Some(Completed::Failed { .. }))
        || context.native_live_objects().textures != native_baseline.textures
        || owner.take_failure().is_some()
        || owner.stats().texture_transient_peak <= 64 << 20
        // The native texture was created and then discarded by the measured-size check: it counts as created, and is
        // not alive.
        || owner.stats().textures_created != 1
        || owner.stats().live_textures != 0
        || !matches!(
            owner.shutdown(Instant::now() + Duration::from_secs(3)),
            ck_gpu_metal::StoreCleanup::Proven
        )
    {
        eprintln!(
            "measured budget refusal: not kept as a per-item failure or transient peak missing"
        );
        return false;
    }

    verify_lost_ready_wake(context)
        && verify_panicking_payload_wake(context)
        && verify_room_wake_panic(context)
        && verify_one_deadline(context)
}

fn verify_oversized_image_is_alone(context: &Arc<MetalContext>) -> bool {
    if !verify_oversized_early_release_control(context) {
        return false;
    }
    let worker_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            block_worker: Some(Arc::clone(&worker_gate)),
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("oversized batch: start failed: {error}");
            return false;
        }
    };
    for (tag, width, height) in [(101_u32, 1_u32, 1_u32), (102, 8192, 2048), (103, 1, 1)] {
        let length = usize::try_from(width * height * 4).expect("bounded image size");
        if port
            .offer(UploadItem {
                tag,
                width,
                height,
                pixels: Arc::new(Pixels {
                    bytes: vec![tag.to_le_bytes()[0]; length],
                    drops: None,
                }),
            })
            .is_err()
        {
            eprintln!("oversized batch: offer refused");
            return false;
        }
    }
    if let Err(reason) = oversized_batch_precondition(&owner.stats()) {
        eprintln!("oversized batch: precondition failed before worker release: {reason}");
        open_spill_worker(&worker_gate);
        return false;
    }
    let (mutex, changed) = &*worker_gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut results = Vec::new();
    while results.len() < 3 {
        owner.submit();
        owner.poll(&mut results);
        if Instant::now() >= until {
            eprintln!("oversized batch: timed out");
            return false;
        }
        thread::yield_now();
    }
    let tags: Vec<_> = results
        .iter()
        .map(|item| match item {
            Completed::Ready(texture) => Some(texture.tag),
            Completed::Failed { .. } => None,
        })
        .collect();
    if tags.iter().any(Option::is_none) {
        eprintln!("oversized batch: an admitted image failed");
        return false;
    }
    drop(results);
    let stats = owner.stats();
    if stats.batches_prepared != 3
        || stats.images_per_batch_max != 1
        || stats.staging_bytes_peak > TextureLimits::default().staging_bytes
    {
        eprintln!("oversized batch: the large image did not occupy a singleton bounded batch");
        return false;
    }
    matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    )
}

fn oversized_batch_precondition(stats: &ck_gpu_metal::TextureStats) -> Result<(), String> {
    if stats.prepared_images == 3 && stats.batches_prepared == 0 && stats.batches_submitted == 0 {
        Ok(())
    } else {
        Err(format!(
            "C precondition: expected 3 queued images and no prepared/submitted batch, got prepared_images={}, batches_prepared={}, batches_submitted={}",
            stats.prepared_images, stats.batches_prepared, stats.batches_submitted
        ))
    }
}

fn verify_oversized_early_release_control(context: &Arc<MetalContext>) -> bool {
    let completion_gate = Arc::new(AtomicI32::new(0));
    let worker_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            completion_gate: Some(Arc::clone(&completion_gate)),
            block_worker: Some(Arc::clone(&worker_gate)),
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("oversized early-release control: start failed: {error}");
            return false;
        }
    };
    let offered = port
        .offer(UploadItem {
            tag: 104_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![104; 4],
                drops: None,
            }),
        })
        .is_ok();
    open_spill_worker(&worker_gate);
    let validation = if offered {
        let deadline = Instant::now() + VERIFY_DEADLINE;
        while owner.stats().batches_submitted == 0 && Instant::now() < deadline {
            owner.submit();
            thread::yield_now();
        }
        if owner.stats().batches_submitted == 0 {
            Err("control upload was not submitted".to_owned())
        } else {
            match oversized_batch_precondition(&owner.stats()) {
                Err(reason) if reason.starts_with("C precondition:") => Ok(reason),
                Err(reason) => Err(format!("wrong precondition failure: {reason}")),
                Ok(()) => Err("early release unexpectedly satisfied the precondition".to_owned()),
            }
        }
    } else {
        Err("control upload was refused".to_owned())
    };
    completion_gate.store(1, Ordering::Release);
    let cleanup_until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    while completed.is_empty() && Instant::now() < cleanup_until {
        owner.poll(&mut completed);
        thread::yield_now();
    }
    let cleanup = owner.shutdown(Instant::now() + Duration::from_secs(3));
    match (validation, cleanup) {
        (Ok(reason), ck_gpu_metal::StoreCleanup::Proven) => {
            eprintln!("oversized early-release control: captured named value: {reason}");
            true
        }
        (validation, cleanup) => {
            eprintln!(
                "oversized early-release control failed: {validation:?}; cleanup={cleanup:?}"
            );
            false
        }
    }
}

fn verify_incomplete_shutdown_proof_keeps_charge(
    owner: &mut ck_gpu_metal::TextureOwner<u32>,
) -> Result<(), &'static str> {
    let before = owner.stats();
    let incomplete = owner.prove(Instant::now() + Duration::from_millis(20));
    if incomplete.is_complete() {
        return Err("outstanding completion was incorrectly proven");
    }
    owner.release(incomplete);
    let after_incomplete_release = owner.stats();
    if after_incomplete_release.live_textures != before.live_textures
        || after_incomplete_release.staging_bytes != before.staging_bytes
    {
        return Err("outstanding completion was incorrectly proven");
    }
    let retained = owner.stats();
    if retained.live_textures != before.live_textures
        || retained.staging_bytes != before.staging_bytes
        || retained.live_textures == 0
    {
        return Err("unproven state released a device-dependent charge");
    }
    Ok(())
}

fn verify_delayed_shutdown_incomplete_proof(context: &Arc<MetalContext>) -> bool {
    let completion_gate = Arc::new(AtomicI32::new(0));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            max_prepared_images: 2,
            max_upload_images_per_batch: 1,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            completion_gate: Some(Arc::clone(&completion_gate)),
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("delayed shutdown proof: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 66_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![66; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        eprintln!("delayed shutdown proof: upload was refused");
        completion_gate.store(1, Ordering::Release);
        let _ = owner.shutdown(Instant::now() + Duration::from_secs(3));
        return false;
    }
    let submit_until = Instant::now() + VERIFY_DEADLINE;
    while owner.stats().batches_submitted == 0 && Instant::now() < submit_until {
        owner.submit();
        thread::yield_now();
    }
    if owner.stats().batches_submitted != 1 {
        eprintln!("delayed shutdown proof: expected one submitted batch");
        completion_gate.store(1, Ordering::Release);
        let _ = owner.shutdown(Instant::now() + Duration::from_secs(3));
        return false;
    }
    if let Err(error) = verify_incomplete_shutdown_proof_keeps_charge(&mut owner) {
        eprintln!("delayed shutdown proof: {error}");
        completion_gate.store(1, Ordering::Release);
        let _ = owner.shutdown(Instant::now() + Duration::from_secs(3));
        return false;
    }
    completion_gate.store(1, Ordering::Release);
    if !matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    ) {
        eprintln!("delayed shutdown proof: later proof did not complete");
        return false;
    }
    eprintln!("delayed shutdown proof: closed-gate proof incomplete; later proof Proven");
    true
}

fn verify_incomplete_shutdown_proof_control(context: &Arc<MetalContext>) -> bool {
    let completion_gate = Arc::new(AtomicI32::new(0));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            max_prepared_images: 2,
            max_upload_images_per_batch: 1,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            completion_gate: Some(Arc::clone(&completion_gate)),
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("incomplete proof control: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 67_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![67; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        eprintln!("incomplete proof control: upload was refused");
        completion_gate.store(1, Ordering::Release);
        let _ = owner.shutdown(Instant::now() + Duration::from_secs(3));
        return false;
    }
    let submit_until = Instant::now() + VERIFY_DEADLINE;
    while owner.stats().batches_submitted == 0 && Instant::now() < submit_until {
        owner.submit();
        thread::yield_now();
    }
    if owner.stats().batches_submitted != 1 {
        eprintln!("incomplete proof control: expected one submitted batch");
        completion_gate.store(1, Ordering::Release);
        let _ = owner.shutdown(Instant::now() + Duration::from_secs(3));
        return false;
    }
    completion_gate.store(1, Ordering::Release);
    let completion_until = Instant::now() + VERIFY_DEADLINE;
    while !owner.completion_arrived_unpolled() && Instant::now() < completion_until {
        thread::yield_now();
    }
    if !owner.completion_arrived_unpolled() {
        eprintln!("incomplete proof control: completion was not held unpolled");
        let _ = owner.shutdown(Instant::now() + Duration::from_secs(3));
        return false;
    }
    let controlled_failure = verify_incomplete_shutdown_proof_keeps_charge(&mut owner);
    let cleanup = owner.shutdown(Instant::now() + Duration::from_secs(3));
    if controlled_failure != Err("outstanding completion was incorrectly proven")
        || !matches!(cleanup, ck_gpu_metal::StoreCleanup::Proven)
    {
        eprintln!(
            "incomplete proof control: expected the incomplete assertion to fail as a value; result={controlled_failure:?}, cleanup={cleanup:?}"
        );
        return false;
    }
    eprintln!("incomplete proof control: completed batch was observed unpolled before proof");
    true
}

fn verify_shutdown_gate_release_after_proof_enters(context: &Arc<MetalContext>) -> bool {
    let completion_gate = Arc::new(AtomicI32::new(0));
    let (port, owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            max_prepared_images: 2,
            max_upload_images_per_batch: 1,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            completion_gate: Some(Arc::clone(&completion_gate)),
            ..Default::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("delayed shutdown control: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 64_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![64; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let (result_sender, result_receiver) = std::sync::mpsc::channel();
    let mut owner = owner;
    let shutdown_thread = thread::spawn(move || {
        let submit_deadline = Instant::now() + VERIFY_DEADLINE;
        while !owner.submit() && Instant::now() < submit_deadline {
            thread::yield_now();
        }
        if owner.stats().batches_submitted != 1 {
            let _ = result_sender.send(Err("held upload did not submit".to_owned()));
            return;
        }
        let result = owner.shutdown(Instant::now() + Duration::from_secs(3));
        let _ = result_sender.send(Ok(result));
    });
    // The offer probe is retried only when room is available. Once shutdown enters prove(), it sets
    // the store's stopping state before its bounded worker/completion proof; a refused offer with
    // room available is the observable phase boundary that orders opening the held completion.
    let port = port.clone();
    let mut offered_probe = false;
    let until = Instant::now() + VERIFY_DEADLINE;
    let entered = loop {
        if port.room() > 0 {
            let probe = UploadItem {
                tag: 65_u32,
                width: 1,
                height: 1,
                pixels: Arc::new(Pixels {
                    bytes: vec![65; 4],
                    drops: None,
                }),
            };
            match port.offer(probe) {
                Ok(()) => offered_probe = true,
                Err(_) if port.room() > 0 => break true,
                Err(_) => {}
            }
        }
        if Instant::now() >= until {
            break false;
        }
        thread::yield_now();
    };
    completion_gate.store(1, Ordering::Release);
    let result = result_receiver.recv_timeout(Duration::from_secs(4));
    let joined = shutdown_thread.join().is_ok();
    let proven = result
        .as_ref()
        .is_ok_and(|cleanup| matches!(cleanup, Ok(ck_gpu_metal::StoreCleanup::Proven)));
    if !entered || !joined || !proven {
        eprintln!(
            "delayed shutdown control failed: proof_entered={entered}, queued_probe={offered_probe}, result={result:?}, joined={joined}"
        );
        return false;
    }
    eprintln!(
        "delayed shutdown control: completion gate opened after proof entered; cleanup Proven"
    );
    true
}

fn verify_closed_envelope_proof(context: &Arc<MetalContext>) -> bool {
    let native_baseline = context.native_live_objects();
    let ready = Arc::new(AtomicUsize::new(0));
    let ready_wake = Arc::clone(&ready);
    let wakes = TextureWakes {
        ready_to_submit: Some(Arc::new(move || {
            ready_wake.fetch_add(1, Ordering::SeqCst);
        })),
        completed: None,
        room: None,
    };
    let (port, mut owner) =
        match TextureStore::start(Arc::clone(context), TextureLimits::default(), wakes) {
            Ok(store) => store,
            Err(error) => {
                eprintln!("closed envelope proof: start failed: {error}");
                return false;
            }
        };
    if port
        .offer(UploadItem {
            tag: 85_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![85; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    while Instant::now() < until {
        let stats = owner.stats();
        let live = context.native_live_objects();
        if ready.load(Ordering::SeqCst) != 0
            && stats.live_textures == 1
            && stats.staging_bytes != 0
            && live.textures == native_baseline.textures + 1
            && live.batches == native_baseline.batches + 1
        {
            break;
        }
        thread::yield_now();
    }
    let before = owner.stats();
    let live_before = context.native_live_objects();
    if ready.load(Ordering::SeqCst) == 0
        || before.live_textures != 1
        || before.staging_bytes == 0
        || live_before.textures != native_baseline.textures + 1
        || live_before.batches != native_baseline.batches + 1
    {
        eprintln!(
            "closed envelope proof: worker did not retain a closed lease: ready={}, stats_textures={}, staging={}, native_textures={}/{}, native_batches={}/{}, baseline={native_baseline:?}, live={live_before:?}",
            ready.load(Ordering::SeqCst),
            before.live_textures,
            before.staging_bytes,
            live_before.textures,
            native_baseline.textures + 1,
            live_before.batches,
            native_baseline.batches + 1,
        );
        return false;
    }
    let proof = owner.prove(Instant::now() + Duration::from_secs(3));
    if owner.stats().live_textures != before.live_textures
        || owner.stats().staging_bytes != before.staging_bytes
        || context.native_live_objects() != live_before
    {
        eprintln!("closed envelope proof: proof released resources before the release phase");
        return false;
    }
    owner.release(proof);
    let after = owner.stats();
    let native_after = context.native_live_objects();
    if after.live_textures != 0
        || after.texture_bytes_reserved != 0
        || after.texture_bytes_measured != 0
        || after.staging_bytes != 0
        // Release-order sequences are monotonic diagnostics; compare all live counts and keep order assertions separate.
        || !same_native_live_counts(native_after, native_baseline)
    {
        eprintln!("closed envelope proof: release left a resource charge behind");
        return false;
    }
    true
}

fn verify_failure_while_prior_batch_is_submitted(context: &Arc<MetalContext>) -> bool {
    let limits = TextureLimits {
        max_prepared_images: 2,
        max_upload_images_per_batch: 1,
        max_upload_bytes_per_batch: 1 << 20,
        ..TextureLimits::default()
    };
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        limits,
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            fail_texture_allocation_at: Some(2),
            completion_delay: Duration::from_millis(300),
            ..ck_gpu_metal::TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("N+1 native failure: start failed: {error}");
            return false;
        }
    };
    for tag in [91_u32, 92] {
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
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut completed = Vec::new();
    let mut failure_seen = false;
    while completed.len() < 2 || !failure_seen {
        owner.submit();
        owner.poll(&mut completed);
        if owner.take_failure().is_some() {
            if failure_seen {
                eprintln!("N+1 native failure: failure was reported twice");
                return false;
            }
            failure_seen = true;
        }
        if Instant::now() >= until {
            eprintln!("N+1 native failure: timed out");
            return false;
        }
        thread::yield_now();
    }
    let first_ready = completed
        .iter()
        .any(|item| matches!(item, Completed::Ready(texture) if texture.tag == 91));
    let second_failed = completed
        .iter()
        .any(|item| matches!(item, Completed::Failed { tag: 92, .. }));
    if !first_ready || !second_failed {
        eprintln!("N+1 native failure: earlier submitted work did not keep its own result");
        return false;
    }
    // The first allocation succeeded, the second failed natively: only the first is a creation.
    if owner.stats().textures_created != 1 {
        eprintln!(
            "N+1 native failure: {} creation(s) counted, not exactly the one that succeeded",
            owner.stats().textures_created
        );
        return false;
    }
    drop(completed);
    if !matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    ) {
        eprintln!("N+1 native failure: unsubmitted failed lease was not reclaimed after proof");
        return false;
    }
    true
}
