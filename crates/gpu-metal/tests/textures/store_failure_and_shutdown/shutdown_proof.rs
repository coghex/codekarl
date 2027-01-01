use crate::{
    Arc, AtomicI32, AtomicUsize, Completed, Duration, Instant, MetalContext, Ordering, Pixels,
    TextureLimits, TextureStore, TextureWakes, UploadItem, VERIFY_DEADLINE,
    same_native_live_counts, thread,
};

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

pub(super) fn verify_delayed_shutdown_incomplete_proof(context: &Arc<MetalContext>) -> bool {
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

pub(super) fn verify_incomplete_shutdown_proof_control(context: &Arc<MetalContext>) -> bool {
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

pub(super) fn verify_shutdown_gate_release_after_proof_enters(context: &Arc<MetalContext>) -> bool {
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

pub(super) fn verify_closed_envelope_proof(context: &Arc<MetalContext>) -> bool {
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

pub(super) fn verify_failure_while_prior_batch_is_submitted(context: &Arc<MetalContext>) -> bool {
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
