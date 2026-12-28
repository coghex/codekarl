//! Core revision-ledger transition table and failure-path verification.

use super::{
    Arc, Duration, Instant, LedgerCleanup, LedgerEvent, LedgerLimits, MetalContext, OfferRefusal,
    Pixels, TextureLedger, TextureLimits, TextureWakes, begin_ledger_reader, report_class_t_margin,
    thread,
};

#[expect(
    clippy::too_many_lines,
    reason = "the transition-table regression run asserts ordered charge and ownership changes"
)]
pub(super) fn verify_revision_ledger(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;

    let limits = LedgerLimits {
        max_extra_revisions: 32,
        max_adoptions_per_frame: 2,
    };
    if (LedgerLimits {
        max_extra_revisions: 0,
        ..limits
    })
    .validate()
    .is_ok()
        || (LedgerLimits {
            max_adoptions_per_frame: 65_537,
            ..limits
        })
        .validate()
        .is_ok()
    {
        eprintln!("ledger: invalid limits were accepted");
        return false;
    }
    let ledger = match TextureLedger::<u32>::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        limits,
        TextureWakes::default(),
        TextureTestHooks::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger: start failed: {error}");
            return false;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    let offer = |ledger: &TextureLedger<u32>, key, revision, color| {
        ledger.offer(
            key,
            revision,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![color, color.wrapping_add(1), color.wrapping_add(2), 255],
                drops: None,
            }),
        )
    };
    let wait_prepared = |ledger: &TextureLedger<u32>,
                         key,
                         revision,
                         events: &mut Vec<LedgerEvent<u32>>| {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            ledger.pump(events);
            if events.iter().any(|event| matches!(event, LedgerEvent::Prepared { key: found, revision: found_revision } if *found == key && *found_revision == revision)) {
                events.clear();
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::yield_now();
        }
    };
    if offer(&ledger, 1, 1, 10).is_err()
        || !wait_prepared(&ledger, 1, 1, &mut events)
        || ledger.commit(1, 1).is_err()
    {
        eprintln!("ledger: L1/L3/L5 initial revision failed");
        return false;
    }
    let mut adopted = Vec::new();
    ledger.adopt(2, &mut adopted);
    if adopted != [(1, 1)]
        || ledger.stats().baseline_charges != 1
        || ledger.stats().extra_revisions != 0
    {
        eprintln!("ledger: L7 initial adoption or baseline charge mismatch");
        return false;
    }

    // L8/L9/L12: an old submitted frame reads revision 1 while revision 2 is adopted.
    if offer(&ledger, 1, 2, 30).is_err()
        || !wait_prepared(&ledger, 1, 2, &mut events)
        || ledger.commit(1, 2).is_err()
    {
        eprintln!("ledger: replacement preparation/commit failed");
        return false;
    }
    let (mut command, ticket) =
        match begin_ledger_reader(&ledger, 1, Duration::from_millis(600), false) {
            Ok(pair) => pair,
            Err(error) => {
                eprintln!("ledger: frame setup: {error}");
                return false;
            }
        };
    if ledger.begin_frame().is_ok() || ledger.stats().live_pins != 1 {
        eprintln!("ledger: L17 second building ticket was not refused without changing pins");
        return false;
    }
    if ticket.prepare_submit(&mut command).is_err()
        || command.commit().is_err()
        || ticket.submitted().is_err()
    {
        eprintln!("ledger: L9 reader submission failed");
        return false;
    }
    let pending_ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger: pending-ticket overlap was refused too early: {error:?}");
            return false;
        }
    };
    let Some(pending_texture) = pending_ticket.resolve(1) else {
        eprintln!("ledger: pending-ticket overlap could not resolve active texture");
        return false;
    };
    let mut pending_command = match pending_texture.test_reader(Duration::ZERO, false) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("ledger: pending-ticket reader creation failed: {error}");
            return false;
        }
    };
    drop(pending_texture);
    if !matches!(
        pending_ticket.prepare_submit(&mut pending_command),
        Err(ck_gpu_metal::LedgerError::TicketBusy)
    ) || pending_ticket.discarded().is_err()
    {
        eprintln!("ledger: prepare_submit did not refuse before an earlier token completed");
        return false;
    }
    adopted.clear();
    ledger.adopt(2, &mut adopted);
    if adopted != [(1, 2)] || ledger.stats().extra_revisions != 1 || ledger.stats().retired != 1 {
        eprintln!(
            "ledger: L7 charge swap or pinned retirement failed: adopted={adopted:?}, stats={:?}",
            ledger.stats()
        );
        return false;
    }
    let started = Instant::now();
    ledger.pump(&mut events);
    let pump_elapsed = started.elapsed();
    report_class_t_margin(
        "delayed frame pump",
        pump_elapsed,
        Duration::from_millis(100),
    );
    if pump_elapsed > Duration::from_millis(100) || command.readback().is_ok() {
        eprintln!("ledger: pump waited or readback succeeded before completion");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(4);
    while command.readback().is_err() && Instant::now() < until {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    if command.readback().ok().as_deref() != Some(&[10, 11, 12, 255][..]) {
        eprintln!("ledger: delayed old frame did not read revision 1 pixels");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(2);
    while ledger.stats().tickets_submitted_pending != 0 && Instant::now() < until {
        ledger.pump(&mut events);
    }
    ledger.pump(&mut events);
    if ledger.stats().extra_revisions != 0 || ledger.stats().releases == 0 {
        eprintln!("ledger: L12 failed to release old revision after token completion");
        return false;
    }
    let mut active = match begin_ledger_reader(&ledger, 1, Duration::ZERO, false) {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("ledger: new frame setup: {error}");
            return false;
        }
    };
    if active.1.prepare_submit(&mut active.0).is_err()
        || active.0.commit().is_err()
        || active.1.submitted().is_err()
    {
        eprintln!("ledger: second frame failed");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(2);
    while active.0.readback().is_err() && Instant::now() < until {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    if active.0.readback().ok().as_deref() != Some(&[30, 31, 32, 255][..]) {
        eprintln!("ledger: frame after adoption did not read revision 2");
        return false;
    }
    while ledger.stats().tickets_submitted_pending != 0 && Instant::now() < until {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    let ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger: not-committed ticket setup: {error:?}");
            return false;
        }
    };
    let Some(texture) = ticket.resolve(1) else {
        eprintln!("ledger: not-committed resolve failed");
        return false;
    };
    let mut uncommitted = match texture.test_reader(Duration::ZERO, false) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("ledger: not-committed reader creation failed: {error}");
            return false;
        }
    };
    drop(texture);
    if ticket.prepare_submit(&mut uncommitted).is_err() || ticket.not_committed().is_err() {
        eprintln!("ledger: L10 not_committed did not end its pins");
        return false;
    }
    drop(uncommitted);
    if ledger.stats().live_pins != 0 {
        eprintln!("ledger: not_committed leaked frame pins");
        return false;
    }

    // L6 reject-before-commit and L5 replacement of an older committed candidate.
    for (revision, color) in [(3, 50), (4, 70)] {
        if offer(&ledger, 1, revision, color).is_err()
            || !wait_prepared(&ledger, 1, revision, &mut events)
        {
            eprintln!("ledger: candidate {revision} was not prepared");
            return false;
        }
        if revision == 3 {
            if ledger.reject(1, revision).is_err() {
                eprintln!("ledger: L6 reject failed");
                return false;
            }
            ledger.pump(&mut events);
            if ledger.stats().prepared != 0 || ledger.stats().active != 1 {
                eprintln!("ledger: rejected revision became visible");
                return false;
            }
        } else if ledger.commit(1, revision).is_err() {
            eprintln!("ledger: commit after reject failed");
            return false;
        }
    }
    for (revision, color) in [(5, 80), (6, 85)] {
        if offer(&ledger, 1, revision, color).is_err()
            || !wait_prepared(&ledger, 1, revision, &mut events)
            || ledger.commit(1, revision).is_err()
        {
            eprintln!("ledger: second pre-boundary commit {revision} failed");
            return false;
        }
    }
    ledger.pump(&mut events);
    adopted.clear();
    ledger.adopt(2, &mut adopted);
    if adopted != [(1, 6)] || ledger.stats().committed_waiting_for_boundary != 0 {
        eprintln!("ledger: L5 older committed candidate survived the newer commit: {adopted:?}");
        return false;
    }
    for (key, color) in [(10, 90), (11, 100), (12, 110), (13, 120), (14, 130)] {
        if offer(&ledger, key, 1, color).is_err()
            || !wait_prepared(&ledger, key, 1, &mut events)
            || ledger.commit(key, 1).is_err()
        {
            eprintln!("ledger: adoption-limit setup failed for {key}");
            return false;
        }
    }
    adopted.clear();
    ledger.adopt(usize::MAX, &mut adopted);
    if adopted.len() != 2 || ledger.stats().adoptions_last_boundary != 2 {
        eprintln!("ledger: adoption cap was not enforced");
        return false;
    }
    adopted.clear();
    ledger.adopt(usize::MAX, &mut adopted);
    if adopted.len() != 2 {
        eprintln!("ledger: second adoption boundary wrong");
        return false;
    }
    adopted.clear();
    ledger.adopt(usize::MAX, &mut adopted);
    if adopted.len() != 1 {
        eprintln!("ledger: third adoption boundary wrong");
        return false;
    }

    // L10 discarded pin, L13/L14 retire without later caller action; in-flight completion joins retirement.
    let ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger: discard ticket: {error:?}");
            return false;
        }
    };
    let Some(texture) = ticket.resolve(10) else {
        eprintln!("ledger: key 10 inactive");
        return false;
    };
    drop(texture);
    ticket.discarded().ok();
    ledger.retire_key(10);
    if !matches!(
        ledger.offer(
            10,
            2,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![1, 2, 3, 255],
                drops: None
            })
        ),
        Err(OfferRefusal::KeyRetiring)
    ) {
        eprintln!("ledger: L2 retiring-key refusal failed");
        return false;
    }
    loop {
        ledger.pump(&mut events);
        if events
            .iter()
            .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 10 }))
        {
            break;
        }
        if Instant::now() >= deadline {
            eprintln!("ledger: L14 retirement event did not arrive");
            return false;
        }
        thread::yield_now();
    }
    events.clear();

    // Prove with an outstanding submitted frame is non-destructive; completion then permits release.
    let (mut reader, ticket) =
        match begin_ledger_reader(&ledger, 1, Duration::from_millis(100), false) {
            Ok(pair) => pair,
            Err(error) => {
                eprintln!("ledger: proof reader setup: {error}");
                return false;
            }
        };
    if ticket.prepare_submit(&mut reader).is_err()
        || reader.commit().is_err()
        || ticket.submitted().is_err()
    {
        eprintln!("ledger: proof reader submit failed");
        return false;
    }
    ledger.retire_key(1);
    let native_before = context.native_live_objects();
    let proof = ledger.prove(Instant::now() + Duration::from_millis(10));
    if proof.is_complete() || context.native_live_objects() != native_before {
        eprintln!("ledger: L16 incomplete proof released native objects");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(2);
    while reader.readback().is_err() && Instant::now() < until {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    ledger.retire_key(11);
    ledger.retire_key(12);
    ledger.retire_key(13);
    ledger.retire_key(14);
    let mut end_events = Vec::new();
    let until = Instant::now() + Duration::from_secs(2);
    while ledger.stats().active
        + ledger.stats().retired
        + ledger.stats().committed_waiting_for_boundary
        > 0
        && Instant::now() < until
    {
        ledger.pump(&mut end_events);
    }
    match ledger.shutdown(Instant::now() + Duration::from_secs(3)) {
        LedgerCleanup::Proven => {}
        LedgerCleanup::Unproven { reason } => {
            eprintln!("ledger: final proof failed: {reason}");
            return false;
        }
    }
    if ledger.stats().upload.texture_bytes_reserved != 0 || ledger.stats().upload.staging_bytes != 0
    {
        eprintln!("ledger: proven shutdown left upload charges");
        return false;
    }

    // L11: uncertain tickets retain their pins and native graph for process lifetime.
    let uncertain = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        limits,
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger: uncertain setup: {error}");
            return false;
        }
    };
    if offer(&uncertain, 77, 1, 140).is_err()
        || !wait_prepared(&uncertain, 77, 1, &mut events)
        || uncertain.commit(77, 1).is_err()
    {
        eprintln!("ledger: uncertain setup upload failed");
        return false;
    }
    adopted.clear();
    uncertain.adopt(2, &mut adopted);
    let ticket = match uncertain.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger: uncertain ticket: {error:?}");
            return false;
        }
    };
    let Some(_texture) = ticket.resolve(77) else {
        eprintln!("ledger: uncertain resolve failed");
        return false;
    };
    let proof = uncertain.prove(Instant::now() + Duration::from_millis(5));
    if proof.is_complete() {
        eprintln!("ledger: live building ticket was proven complete");
        return false;
    }
    drop(ticket);
    let mut failure_events = Vec::new();
    uncertain.pump(&mut failure_events);
    if !failure_events
        .iter()
        .any(|e| matches!(e, LedgerEvent::GpuFailure { .. }))
        || !matches!(
            uncertain.shutdown(Instant::now() + Duration::from_millis(5)),
            LedgerCleanup::Unproven { .. }
        )
        || uncertain.stats().tickets_uncertain != 1
    {
        eprintln!("ledger: L11 uncertain outcome was not retained and latched");
        return false;
    }
    true
}

#[expect(
    clippy::too_many_lines,
    reason = "the two independent GPU failure paths share one cleanup assertion"
)]
pub(super) fn verify_ledger_failures(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let limits = LedgerLimits::default();
    let upload = match TextureLedger::<u32>::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        limits,
        TextureWakes::default(),
        TextureTestHooks {
            error_completion: true,
            ..TextureTestHooks::default()
        },
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger failure: upload ledger start failed: {error}");
            return false;
        }
    };
    if upload
        .offer(
            1,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![1, 2, 3, 255],
                drops: None,
            }),
        )
        .is_err()
    {
        eprintln!("ledger failure: upload offer failed");
        return false;
    }
    let mut events = Vec::new();
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::GpuFailure { .. }))
    {
        upload.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger failure: upload error was not surfaced");
            return false;
        }
        thread::yield_now();
    }
    upload.pump(&mut events);
    if events
        .iter()
        .filter(|event| matches!(event, LedgerEvent::GpuFailure { .. }))
        .count()
        != 1
        || !events.iter().any(|event| {
            matches!(
                event,
                LedgerEvent::UploadFailed {
                    key: 1,
                    revision: 1,
                    ..
                }
            )
        })
        || !matches!(
            upload.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!("ledger failure: L4/L15 upload failure was duplicated or not proven safely");
        return false;
    }

    let frame = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        limits,
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger failure: frame ledger start failed: {error}");
            return false;
        }
    };
    if frame
        .offer(
            2,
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
        eprintln!("ledger failure: frame upload offer failed");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        frame.pump(&mut events);
        if events.iter().any(|event| {
            matches!(
                event,
                LedgerEvent::Prepared {
                    key: 2,
                    revision: 1
                }
            )
        }) {
            break;
        }
        if Instant::now() >= until {
            eprintln!("ledger failure: frame upload timed out");
            return false;
        }
        thread::yield_now();
    }
    if frame.commit(2, 1).is_err() {
        eprintln!("ledger failure: frame commit failed");
        return false;
    }
    let mut adopted = Vec::new();
    frame.adopt(1, &mut adopted);
    let (mut command, ticket) = match begin_ledger_reader(&frame, 2, Duration::ZERO, true) {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("ledger failure: frame reader: {error}");
            return false;
        }
    };
    if ticket.prepare_submit(&mut command).is_err()
        || command.commit().is_err()
        || ticket.submitted().is_err()
    {
        eprintln!("ledger failure: frame error token submission failed");
        return false;
    }
    events.clear();
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::GpuFailure { .. }))
    {
        frame.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger failure: frame token error was not surfaced");
            return false;
        }
        thread::yield_now();
    }
    frame.pump(&mut events);
    if events
        .iter()
        .filter(|event| matches!(event, LedgerEvent::GpuFailure { .. }))
        .count()
        != 1
        || !matches!(
            frame.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!("ledger failure: L15 frame failure was duplicated or left an unproven graph");
        return false;
    }
    true
}
