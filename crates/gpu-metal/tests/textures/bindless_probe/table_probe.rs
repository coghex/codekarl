use crate::{
    Arc, BindlessLimits, BindlessProbe, Duration, Instant, LedgerCleanup, LedgerLimits,
    MetalContext, Pixels, TextureLedger, TextureLimits, TextureWakes, check_table_probe, env,
    table_resource_id, thread, wait_ledger_prepared,
};

#[expect(
    clippy::too_many_lines,
    reason = "the probe walks one ordered publication, pin, retirement and shutdown lifecycle"
)]
pub(crate) fn verify_bindless_table_probe(context: &Arc<MetalContext>) -> bool {
    const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bindless_probe.metallib"));
    let provider = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("bindless probe: checker provider start failed: {error}");
            return false;
        }
    };
    if provider
        .offer(
            90,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![9, 8, 7, 255],
                drops: None,
            }),
        )
        .is_err()
    {
        return false;
    }
    let mut events = Vec::new();
    if !wait_ledger_prepared(context, &provider, 90, 1, &mut events)
        || provider.commit(90, 1).is_err()
    {
        eprintln!("bindless probe: checker texture did not prepare");
        return false;
    }
    let mut adopted = Vec::new();
    provider.adopt(1, &mut adopted);
    let checker_ticket = match provider.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("bindless probe: checker ticket failed: {error:?}");
            return false;
        }
    };
    let Some(checker) = checker_ticket.resolve(90) else {
        eprintln!("bindless probe: checker texture did not resolve");
        return false;
    };
    let ledger = match TextureLedger::<u32>::start_bindless(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        BindlessLimits {
            texture_slots: 8,
            max_textures: 4,
            max_extra_revisions: 2,
        },
        128 * 1024 * 1024,
        0,
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("bindless probe: ledger start failed: {error}");
            return false;
        }
    };
    // Prepare before checker binding, as the presenter can pump texture uploads while its
    // first frame is still waiting for the checker to become resident.
    if ledger
        .offer(
            1,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![31, 41, 51, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 1, 1, &mut events)
    {
        eprintln!("bindless probe: pre-checker revision did not prepare");
        return false;
    }
    let Some(first_slot) = ledger.test_native_slot(1, 1) else {
        eprintln!("bindless probe: pre-checker revision had no native slot");
        return false;
    };
    if first_slot != 1 {
        eprintln!("bindless probe: pre-checker revision used unexpected probe slot {first_slot}");
        return false;
    }
    if let Err(error) = ledger.test_bind_checker(&checker) {
        eprintln!("bindless probe: checker binding failed: {error}");
        return false;
    }
    drop(checker);
    let Some(initial) = ledger.test_bindless_entries(0) else {
        eprintln!("bindless probe: initial table values unavailable");
        return false;
    };
    if initial[0] == 0 || initial[0] != initial[1] {
        eprintln!("bindless probe: both tables were not initialized to the checker");
        return false;
    }
    let checker_pixel = [9, 8, 7, 255];
    if !check_table_probe(context, &ledger, LIBRARY, 0, [checker_pixel; 8]) {
        eprintln!("bindless probe: pre-checker staged entry became visible before commit");
        return false;
    }

    if ledger.commit(1, 1).is_err() {
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let mut first_revision_pixels = [checker_pixel; 8];
    first_revision_pixels[first_slot as usize] = [31, 41, 51, 255];
    if adopted != [(1, 1)]
        || !check_table_probe(context, &ledger, LIBRARY, first_slot, first_revision_pixels)
    {
        eprintln!("bindless probe: first publication did not switch the sampled table epoch");
        return false;
    }

    if ledger
        .offer(
            3,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![15, 25, 35, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 3, 1, &mut events)
        || ledger.commit(3, 1).is_err()
    {
        eprintln!("bindless probe: third active revision did not prepare and commit");
        return false;
    }
    let Some(third_slot) = ledger.test_native_slot(3, 1) else {
        eprintln!("bindless probe: third active revision had no native slot");
        return false;
    };
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let mut original_pixels = first_revision_pixels;
    original_pixels[third_slot as usize] = [15, 25, 35, 255];
    if adopted != [(3, 1)]
        || !check_table_probe(context, &ledger, LIBRARY, third_slot, original_pixels)
    {
        eprintln!("bindless probe: third key did not publish in its own table slot");
        return false;
    }

    // Keep the old table pinned while checking first and repeated resolution around publication.
    let old_ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("bindless probe: old epoch ticket failed: {error:?}");
            return false;
        }
    };
    let Some(old_view) = old_ticket.bindless() else {
        return false;
    };
    let old_id = match table_resource_id(old_view, first_slot) {
        Ok(id) => id,
        Err(error) => {
            eprintln!("bindless probe: old table read failed: {error}");
            return false;
        }
    };
    if ledger
        .offer(
            1,
            2,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![71, 81, 91, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 1, 2, &mut events)
        || ledger.commit(1, 2).is_err()
    {
        eprintln!("bindless probe: replacement did not prepare and commit");
        return false;
    }
    if ledger
        .offer(
            3,
            2,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![17, 27, 37, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 3, 2, &mut events)
        || ledger.commit(3, 2).is_err()
    {
        eprintln!("bindless probe: third-key replacement did not prepare and commit");
        return false;
    }
    let Some(replacement_slot) = ledger.test_native_slot(1, 2) else {
        eprintln!("bindless probe: replacement had no native slot");
        return false;
    };
    let Some(third_cached) = old_ticket.resolve_slot(3) else {
        eprintln!("bindless probe: third key did not resolve in the pinned table");
        return false;
    };
    if third_cached != (third_slot, 1) {
        eprintln!("bindless probe: third key resolved to the wrong pinned slot");
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    if !adopted.is_empty()
        || ledger.stats().committed_waiting_for_boundary != 2
        || table_resource_id(old_view, first_slot).ok() != Some(old_id)
    {
        eprintln!("bindless probe: adoption changed mappings while ticket resolution was open");
        return false;
    }
    let Some((first_after_attempt_slot, first_after_attempt_revision)) = old_ticket.resolve_slot(1)
    else {
        eprintln!("bindless probe: first resolution after blocked adoption failed");
        return false;
    };
    let Some(first_after_attempt) = old_ticket.resolve(1) else {
        eprintln!("bindless probe: first texture resolution after blocked adoption failed");
        return false;
    };
    if first_after_attempt_revision != 1
        || first_after_attempt_slot != first_slot
        || first_after_attempt.native_slot() != first_slot
        || table_resource_id(old_view, first_after_attempt_slot).ok() != Some(old_id)
    {
        eprintln!("bindless probe: first resolution did not match the ticket's pinned table");
        return false;
    }
    let mut frame_reader = match first_after_attempt.test_reader(Duration::ZERO, false) {
        Ok(reader) => reader,
        Err(error) => {
            eprintln!("bindless probe: old revision reader creation failed: {error}");
            return false;
        }
    };
    drop(first_after_attempt);
    if old_ticket.resolve_slot(3) != Some((third_slot, 1))
        || old_ticket
            .resolve(3)
            .is_none_or(|texture| texture.native_slot() != third_slot)
    {
        eprintln!("bindless probe: repeated resolution changed across blocked adoption");
        return false;
    }

    ledger.retire_key(3);
    if old_ticket.resolve_slot(3) != Some((third_slot, 1))
        || old_ticket
            .resolve(3)
            .is_none_or(|texture| texture.native_slot() != third_slot)
    {
        eprintln!("bindless probe: table-pinned cached slot was lost after retirement");
        return false;
    }

    // Close resolution but keep the table version pinned. Build the probe on that old version,
    // publish the eligible replacement, then submit and read back while the ticket pin remains.
    if old_ticket.prepare_submit(&mut frame_reader).is_err() {
        eprintln!(
            "bindless probe: old epoch ticket did not close resolution at submit preparation"
        );
        return false;
    }
    let mut held_probe = match BindlessProbe::new(context, old_view, LIBRARY, true) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("bindless probe: held probe creation failed: {error}");
            return false;
        }
    };
    adopted.clear();
    ledger.adopt(2, &mut adopted);
    if adopted != [(1, 2)]
        || ledger.test_bindless_entries(first_slot).is_some()
        || table_resource_id(old_view, first_slot).ok() != Some(old_id)
        || table_resource_id(old_view, replacement_slot).ok() != Some(initial[0])
    {
        eprintln!(
            "bindless probe: publication did not wait for resolution close or changed the pinned table"
        );
        return false;
    }
    if held_probe.submit().is_err() {
        eprintln!("bindless probe: old epoch probe submission failed");
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while !held_probe.gpu_done() && Instant::now() < deadline {
        thread::yield_now();
    }
    if !held_probe.gpu_done() || table_resource_id(old_view, first_slot).ok() != Some(old_id) {
        eprintln!("bindless probe: old epoch did not stay pinned through the GPU read");
        return false;
    }
    held_probe.open_gate();
    let deadline = Instant::now() + Duration::from_secs(5);
    let old_pixels = loop {
        if let Ok(pixels) = held_probe.readback() {
            break Some(pixels);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::yield_now();
    };
    // Negative control `pinned_write`: a write of the replacement into this pinned table would
    // make the held probe return the replacement pixels instead of the old revision.
    if old_pixels.as_deref() != Some(original_pixels.as_flattened()) {
        eprintln!("bindless probe: old epoch packet did not read its original pixels");
        return false;
    }
    if frame_reader.commit().is_err() || old_ticket.submitted().is_err() {
        eprintln!("bindless probe: ticket completion token submission failed");
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let frame_pixels = loop {
        ledger.pump(&mut events);
        if let Ok(pixels) = frame_reader.readback() {
            break Some(pixels);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::yield_now();
    };
    if frame_pixels.as_deref() != Some(&[31, 41, 51, 255][..]) {
        eprintln!("bindless probe: ticket completion did not retain the old resolved texture");
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while ledger
        .test_bindless_entries(first_slot)
        .is_none_or(|entries| entries != [initial[0], initial[0]])
        || ledger
            .test_bindless_entries(third_slot)
            .is_none_or(|entries| entries != [initial[0], initial[0]])
    {
        ledger.pump(&mut events);
        thread::yield_now();
        if Instant::now() >= deadline {
            break;
        }
    }
    if ledger
        .test_bindless_entries(first_slot)
        .is_none_or(|entries| entries != [initial[0], initial[0]])
        || ledger
            .test_bindless_entries(third_slot)
            .is_none_or(|entries| entries != [initial[0], initial[0]])
    {
        eprintln!(
            "bindless probe: retired old-table slots did not sanitize after the ticket ended: stats={:?}, releases_pending={}, first={:?}, third={:?}",
            ledger.stats(),
            ledger.has_release_work(),
            ledger.test_bindless_entries(1),
            ledger.test_bindless_entries(third_slot)
        );
        return false;
    }
    let epoch_ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("bindless probe: post-publication ticket failed: {error:?}");
            return false;
        }
    };
    if epoch_ticket
        .bindless()
        .is_none_or(|view| view.epoch != old_view.epoch + 1)
        || epoch_ticket.discarded().is_err()
    {
        eprintln!("bindless probe: epoch did not advance exactly once at the frame boundary");
        return false;
    }
    let mut replacement_pixels = [checker_pixel; 8];
    replacement_pixels[replacement_slot as usize] = [71, 81, 91, 255];
    if !check_table_probe(
        context,
        &ledger,
        LIBRARY,
        replacement_slot,
        replacement_pixels,
    ) {
        eprintln!("bindless probe: replacement table did not expose its texture");
        return false;
    }

    // Reject after spare preparation; both versions must return the candidate slot to the checker.
    if ledger
        .offer(
            2,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![121, 131, 141, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 2, 1, &mut events)
        || ledger.reject(2, 1).is_err()
    {
        eprintln!("bindless probe: rejection setup failed");
        return false;
    }
    let Some(rejected_slot) = ledger.test_native_slot(2, 1) else {
        eprintln!("bindless probe: rejected candidate had no native slot");
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while ledger.stats().retired != 0 && Instant::now() < deadline {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    if ledger.stats().retired != 0
        || ledger
            .test_bindless_entries(rejected_slot)
            .is_none_or(|entries| entries != [initial[0], initial[0]])
    {
        eprintln!("bindless probe: rejected spare slot was not sanitised in both tables");
        return false;
    }
    // No further scene edits occur after retirement; owner passes alone sanitize and release the
    // active replacement slot in both table versions.
    ledger.retire_key(1);
    let deadline = Instant::now() + Duration::from_secs(5);
    while ledger.stats().retired != 0 && Instant::now() < deadline {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    if ledger.stats().retired != 0
        || ledger
            .test_bindless_entries(replacement_slot)
            .is_none_or(|entries| entries != [initial[0], initial[0]])
    {
        eprintln!("bindless probe: retirement did not sanitize without another scene edit");
        return false;
    }

    // Reuse a released slot so the shutdown probe runs beside a live ledger frame token.
    if ledger
        .offer(
            4,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![3, 13, 23, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 4, 1, &mut events)
        || ledger.commit(4, 1).is_err()
    {
        eprintln!("bindless probe: released slot did not prepare a new key");
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let Some(shutdown_slot) = ledger.test_native_slot(4, 1) else {
        eprintln!("bindless probe: new key has no native slot");
        return false;
    };

    // A delayed probe token makes the complete shutdown proof fail. Both the owner drop and
    // the later probe completion preserve the table, residency set and checker allocation.
    let shutdown_ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("bindless probe: shutdown ticket failed: {error:?}");
            return false;
        }
    };
    let Some(shutdown_view) = shutdown_ticket.bindless() else {
        return false;
    };
    let Some(texture) = shutdown_ticket.resolve(4) else {
        eprintln!("bindless probe: shutdown frame did not resolve its active revision");
        return false;
    };
    let mut reader = match texture.test_reader(Duration::from_secs(1), false) {
        Ok(reader) => reader,
        Err(error) => {
            eprintln!("bindless probe: delayed reader creation failed: {error}");
            return false;
        }
    };
    drop(texture);
    let mut shutdown_probe = match BindlessProbe::new(context, shutdown_view, LIBRARY, true) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("bindless probe: shutdown probe creation failed: {error}");
            return false;
        }
    };
    if shutdown_probe.submit().is_err()
        || shutdown_ticket.prepare_submit(&mut reader).is_err()
        || reader.commit().is_err()
        || shutdown_ticket.submitted().is_err()
    {
        eprintln!("bindless probe: shutdown probe submission failed");
        return false;
    }
    let retained = context.native_live_objects();
    if !matches!(
        ledger.shutdown(Instant::now() + Duration::from_millis(10)),
        LedgerCleanup::Unproven { .. }
    ) || context.native_live_objects() != retained
    {
        eprintln!("bindless probe: delayed probe did not make shutdown retain all native objects");
        return false;
    }
    drop(ledger);
    if context.native_live_objects() != retained {
        eprintln!("bindless probe: dropping an unproven ledger released its residency state");
        return false;
    }
    shutdown_probe.open_gate();
    let deadline = Instant::now() + Duration::from_secs(5);
    let probe_pixels = loop {
        if let Ok(pixels) = shutdown_probe.readback() {
            break Some(pixels);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::yield_now();
    };
    let frame_pixels = loop {
        if let Ok(pixels) = reader.readback() {
            break Some(pixels);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::yield_now();
    };
    let mut shutdown_expected = [checker_pixel; 8];
    shutdown_expected[shutdown_slot as usize] = [3, 13, 23, 255];
    if probe_pixels.as_deref() != Some(shutdown_expected.as_flattened())
        || frame_pixels.as_deref() != Some(&[3, 13, 23, 255][..])
        || checker_ticket.discarded().is_err()
        || !matches!(
            provider.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!(
            "bindless probe: held shutdown probe failed to read the checker or provider proof failed"
        );
        return false;
    }
    true
}
