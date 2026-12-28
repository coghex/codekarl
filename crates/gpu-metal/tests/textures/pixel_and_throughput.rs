//! Private/shared upload throughput measurement, pixel-matrix readback and panicking-payload checks.

use super::{
    Arc, Completed, Condvar, Duration, Instant, MetalContext, Mutex, PanickingPayload, Pixels,
    TextureLimits, TextureStore, TextureWakes, UploadItem, VERIFY_DEADLINE, pixel_bytes, thread,
};

pub(super) fn measure_throughput(
    port: &ck_gpu_metal::UploadPort<u32>,
    owner: &mut ck_gpu_metal::TextureOwner<u32>,
) -> Result<(f64, Vec<u8>), String> {
    let mut items = std::collections::VecDeque::with_capacity(2048);
    let mut shared_images = Vec::with_capacity(2048 * 32 * 32 * 4);
    for index in 0..2048_usize {
        let id = u32::try_from(index)
            .map_err(|error| error.to_string())?
            .to_le_bytes();
        let mut bytes = vec![0_u8; 32 * 32 * 4];
        for pixel in bytes.chunks_exact_mut(4) {
            pixel.copy_from_slice(&id);
        }
        shared_images.extend_from_slice(&bytes);
        items.push_back(UploadItem {
            tag: u32::try_from(index).map_err(|error| error.to_string())?,
            width: 32,
            height: 32,
            pixels: Arc::new(Pixels { bytes, drops: None }),
        });
    }
    let started = Instant::now();
    let deadline = started + VERIFY_DEADLINE;
    let mut first_offer = None;
    let mut ready = 0_usize;
    let mut results = Vec::new();
    while ready < 2048 {
        while let Some(item) = items.pop_front() {
            match port.offer(item) {
                Ok(()) => {
                    first_offer.get_or_insert_with(Instant::now);
                }
                Err(ck_gpu_metal::Refused(item)) => {
                    items.push_front(item);
                    break;
                }
            }
        }
        owner.submit();
        owner.poll(&mut results);
        for result in results.drain(..) {
            match result {
                Completed::Ready(texture) => {
                    ready += 1;
                    drop(texture);
                }
                Completed::Failed { tag, reason } => {
                    return Err(format!("image {tag} failed: {reason}"));
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("only {ready}/2048 textures completed"));
        }
        thread::yield_now();
    }
    let elapsed = Instant::now().saturating_duration_since(first_offer.unwrap_or(started));
    if elapsed.is_zero() {
        return Err("throughput measurement interval was zero".to_owned());
    }
    Ok((2048.0 / elapsed.as_secs_f64(), shared_images))
}

#[expect(
    clippy::too_many_lines,
    reason = "the fixture keeps dimensions, pixel checks and cleanup evidence in sequence"
)]
pub(super) fn verify_pixel_matrix(context: &Arc<MetalContext>) -> bool {
    for (tag, width, height) in [
        (11_u32, 1_u32, 1_u32),
        (12, 3, 5),
        (13, 4096, 4096),
        (14, 8192, 2048),
    ] {
        let expected = pixel_bytes(tag, width, height);
        let (port, mut owner) = match TextureStore::start(
            Arc::clone(context),
            TextureLimits::default(),
            TextureWakes::default(),
        ) {
            Ok(store) => store,
            Err(error) => {
                eprintln!("pixel matrix: start failed: {error}");
                return false;
            }
        };
        if port
            .offer(UploadItem {
                tag,
                width,
                height,
                pixels: Arc::new(Pixels {
                    bytes: expected.clone(),
                    drops: None,
                }),
            })
            .is_err()
        {
            eprintln!("pixel matrix: offer refused for {width}x{height}");
            return false;
        }
        let until = Instant::now() + VERIFY_DEADLINE;
        let mut completed = Vec::new();
        loop {
            owner.submit();
            owner.poll(&mut completed);
            if let Some(result) = completed.pop() {
                match result {
                    Completed::Ready(mut texture) => match texture.readback() {
                        Ok(actual) if actual == expected => {}
                        Ok(_) => {
                            eprintln!("pixel matrix: mismatch for {width}x{height}");
                            return false;
                        }
                        Err(error) => {
                            eprintln!("pixel matrix: readback failed: {error}");
                            return false;
                        }
                    },
                    Completed::Failed { reason, .. } => {
                        eprintln!("pixel matrix: upload failed: {reason}");
                        return false;
                    }
                }
                break;
            }
            if Instant::now() >= until {
                eprintln!("pixel matrix: timed out for {width}x{height}");
                return false;
            }
            thread::yield_now();
        }
        if !matches!(
            owner.shutdown(Instant::now() + Duration::from_secs(3)),
            ck_gpu_metal::StoreCleanup::Proven
        ) {
            eprintln!("pixel matrix: shutdown was unproven for {width}x{height}");
            return false;
        }
        let stats = owner.stats();
        if stats.texture_bytes_reserved != 0
            || stats.texture_bytes_measured != 0
            || stats.live_textures != 0
            || stats.staging_bytes != 0
        {
            eprintln!("pixel matrix: a reservation survived dropping the prepared texture");
            return false;
        }
    }

    // These three uploads fit in one ordinary envelope and exercise mixed row widths and offsets.
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            block_worker: Some(Arc::clone(&gate)),
            ..ck_gpu_metal::TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("mixed batch: start failed: {error}");
            return false;
        }
    };
    let expected: Vec<_> = [(21_u32, 1_u32, 1_u32), (22, 3, 5), (23, 32, 32)]
        .into_iter()
        .map(|(tag, width, height)| (tag, pixel_bytes(tag, width, height)))
        .collect();
    for (tag, bytes) in &expected {
        let (width, height) = match tag {
            21 => (1, 1),
            22 => (3, 5),
            _ => (32, 32),
        };
        if port
            .offer(UploadItem {
                tag: *tag,
                width,
                height,
                pixels: Arc::new(Pixels {
                    bytes: bytes.clone(),
                    drops: None,
                }),
            })
            .is_err()
        {
            eprintln!("mixed batch: offer refused");
            return false;
        }
    }
    let (mutex, changed) = &*gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut results = Vec::new();
    while results.len() < expected.len() {
        owner.submit();
        owner.poll(&mut results);
        if Instant::now() >= until {
            eprintln!("mixed batch: timed out");
            return false;
        }
        thread::yield_now();
    }
    let stats = owner.stats();
    let raw_bytes: usize = expected.iter().map(|(_, bytes)| bytes.len()).sum();
    if stats.batches_prepared != 1
        || stats.images_per_batch_max != 3
        || raw_bytes >= 16 * 1024
        || stats.staging_bytes_peak < 16 * 1024
    {
        eprintln!("mixed batch: sizes were not grouped into one ordered envelope");
        return false;
    }
    for result in results {
        match result {
            Completed::Ready(mut texture) => {
                let Some((_, bytes)) = expected.iter().find(|(tag, _)| *tag == texture.tag) else {
                    eprintln!("mixed batch: unknown result tag");
                    return false;
                };
                if !matches!(texture.readback(), Ok(actual) if actual == *bytes) {
                    eprintln!("mixed batch: readback mismatch");
                    return false;
                }
            }
            Completed::Failed { reason, .. } => {
                eprintln!("mixed batch: upload failed: {reason}");
                return false;
            }
        }
    }
    matches!(
        owner.shutdown(Instant::now() + Duration::from_secs(3)),
        ck_gpu_metal::StoreCleanup::Proven
    )
}

pub(super) fn verify_panicking_payload_wake(context: &Arc<MetalContext>) -> bool {
    let wakes = TextureWakes {
        ready_to_submit: Some(Arc::new(|| std::panic::panic_any(PanickingPayload))),
        completed: None,
        room: None,
    };
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        wakes,
        ck_gpu_metal::TextureTestHooks::default(),
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("panic payload wake: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 72_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![72; 4],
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
            eprintln!("panic payload wake: progress failed after independent polling");
            return false;
        }
        thread::yield_now();
    }
    drop(completed);
    let cleanup = owner.shutdown(Instant::now() + Duration::from_secs(3));
    if !matches!(cleanup, ck_gpu_metal::StoreCleanup::Proven) {
        eprintln!("panic payload wake: shutdown was not proven: {cleanup:?}");
        return false;
    }
    if owner.stats().wake_panics != 1 {
        eprintln!("panic payload wake: panic was not contained and counted");
        return false;
    }
    true
}
