use crate::{
    Arc, AtomicI32, Completed, Condvar, Duration, Instant, MetalContext, Mutex, Ordering, Pixels,
    TextureLimits, TextureStore, TextureWakes, UploadItem, VERIFY_DEADLINE, open_spill_worker,
    thread,
};

pub(super) fn verify_oversized_image_is_alone(context: &Arc<MetalContext>) -> bool {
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
