//! Ledger review regressions and linear multi-key resolution checks.

use super::{
    Arc, AtomicUsize, Duration, Instant, LedgerCleanup, LedgerEvent, LedgerLimits, MetalContext,
    OfferRefusal, Ordering, Pixels, TextureLedger, TextureLimits, TextureWakes,
    begin_ledger_reader, thread, wait_ledger_prepared,
};

#[expect(
    clippy::too_many_lines,
    reason = "the review regressions exercise independent retirement, ticket and proof contracts"
)]
pub(super) fn verify_ledger_review_regressions(context: &Arc<MetalContext>) -> bool {
    // B2: a new frame cannot resolve a retired active revision; an older exact pin keeps it alive
    // only until explicit discard. Negative control: resolving after retirement would add a pin.
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger review: retirement ledger start failed: {error}");
            return false;
        }
    };
    if ledger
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
        return false;
    }
    let mut events = Vec::new();
    if !wait_ledger_prepared(context, &ledger, 1, 1, &mut events) || ledger.commit(1, 1).is_err() {
        eprintln!("ledger review: active baseline did not prepare");
        return false;
    }
    let mut adopted = Vec::new();
    ledger.adopt(1, &mut adopted);
    let (mut held_reader, held) =
        match begin_ledger_reader(&ledger, 1, Duration::from_millis(150), false) {
            Ok(pair) => pair,
            Err(error) => {
                eprintln!("ledger review: pre-retirement pin setup failed: {error}");
                return false;
            }
        };
    if held.prepare_submit(&mut held_reader).is_err()
        || held_reader.commit().is_err()
        || held.submitted().is_err()
    {
        eprintln!("ledger review: pre-retirement frame submission failed");
        return false;
    }
    ledger.retire_key(1);
    let after_retirement = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger review: new ticket after retirement failed: {error:?}");
            return false;
        }
    };
    if after_retirement.resolve(1).is_some()
        || ledger.stats().live_pins != 1
        || ledger.stats().retired != 1
    {
        eprintln!(
            "ledger review negative control: retired active revision was resolvable or lost its old pin"
        );
        return false;
    }
    if after_retirement.discarded().is_err() {
        eprintln!("ledger review: post-retirement empty ticket discard failed");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(2);
    while ledger.stats().tickets_submitted_pending != 0 && Instant::now() < until {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    ledger.pump(&mut events);
    if !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 1 }))
        || ledger.stats().retired != 0
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!("ledger review: existing pin did not release retired revision on discard");
        return false;
    }

    // B3: one shutdown call waits for a short-lived frame token under its absolute deadline.
    // Negative control: the old immediate-refusal behavior returns Unproven before the token ends.
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger review: bounded-proof ledger start failed: {error}");
            return false;
        }
    };
    if ledger
        .offer(
            2,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![4, 5, 6, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 2, 1, &mut events)
        || ledger.commit(2, 1).is_err()
    {
        eprintln!("ledger review: bounded-proof upload setup failed");
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let (mut reader, ticket) =
        match begin_ledger_reader(&ledger, 2, Duration::from_millis(80), false) {
            Ok(pair) => pair,
            Err(error) => {
                eprintln!("ledger review: bounded-proof reader setup failed: {error}");
                return false;
            }
        };
    if ticket.prepare_submit(&mut reader).is_err()
        || reader.commit().is_err()
        || ticket.submitted().is_err()
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_secs(2)),
            LedgerCleanup::Proven
        )
    {
        eprintln!(
            "ledger review negative control: one shutdown did not prove a token completing inside its deadline"
        );
        return false;
    }
    if reader.readback().is_err() || ledger.stats().active + ledger.stats().retired != 0 {
        eprintln!("ledger review: successful proof did not end the frame and release the ledger");
        return false;
    }

    // B4 ticket cases: an unsubmitted ticket remains a live pin across prove and retirement, then
    // its explicit discard releases it. Negative control: dropping it would latch uncertainty.
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger review: held-ticket ledger start failed: {error}");
            return false;
        }
    };
    if ledger
        .offer(
            3,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![7, 8, 9, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 3, 1, &mut events)
        || ledger.commit(3, 1).is_err()
    {
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let held = match ledger.begin_frame() {
        Ok(ticket) if ticket.resolve(3).is_some() => ticket,
        _ => return false,
    };
    let native_before = context.native_live_objects();
    if ledger
        .prove(Instant::now() + Duration::from_millis(20))
        .is_complete()
    {
        eprintln!("ledger review: live unsubmitted ticket was proven");
        return false;
    }
    ledger.retire_key(3);
    if ledger.stats().live_pins != 1 || context.native_live_objects() != native_before {
        eprintln!(
            "ledger review negative control: live unsubmitted pin failed to retain its retired texture"
        );
        return false;
    }
    if held.discarded().is_err() {
        eprintln!("ledger review: live unsubmitted ticket discard failed");
        return false;
    }
    ledger.pump(&mut events);
    if !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 3 }))
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!("ledger review: discarded unsubmitted pin did not complete retirement");
        return false;
    }

    // A dropped submitting ticket, not only a building ticket, must conservatively latch failure.
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger review: submitting-ticket ledger start failed: {error}");
            return false;
        }
    };
    if ledger
        .offer(
            4,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![10, 11, 12, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 4, 1, &mut events)
        || ledger.commit(4, 1).is_err()
    {
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let (mut command, ticket) = match begin_ledger_reader(&ledger, 4, Duration::ZERO, false) {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("ledger review: submitting-ticket reader setup failed: {error}");
            return false;
        }
    };
    if ticket.prepare_submit(&mut command).is_err() {
        eprintln!("ledger review: ticket did not enter submitting phase");
        return false;
    }
    drop(ticket);
    ledger.pump(&mut events);
    if ledger.stats().tickets_uncertain != 1
        || !events
            .iter()
            .any(|event| matches!(event, LedgerEvent::GpuFailure { .. }))
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_millis(10)),
            LedgerCleanup::Unproven { .. }
        )
    {
        eprintln!(
            "ledger review negative control: dropped submitting ticket did not latch uncertainty"
        );
        return false;
    }
    drop(command);

    // The room wake follows returned capacity, allowing another take with no new edit. A rejected
    // retiring-key request returns its CPU bytes. Negative control: losing either wake or payload
    // leaves the producer stalled or leaks the source.
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_count = Arc::clone(&wakes);
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits {
            max_prepared_images: 2,
            max_upload_images_per_batch: 1,
            ..TextureLimits::default()
        },
        LedgerLimits {
            max_extra_revisions: 1,
            ..LedgerLimits::default()
        },
        TextureWakes {
            room: Some(Arc::new(move || {
                wake_count.fetch_add(1, Ordering::SeqCst);
            })),
            ..TextureWakes::default()
        },
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger review: room-wake ledger start failed: {error}");
            return false;
        }
    };
    let drops = Arc::new(AtomicUsize::new(0));
    let payload = Arc::new(Pixels {
        bytes: vec![13, 14, 15, 255],
        drops: Some(Arc::clone(&drops)),
    });
    if ledger.offer(5, 1, 1, 1, payload).is_err() {
        return false;
    }
    let payload = Arc::new(Pixels {
        bytes: vec![16, 17, 18, 255],
        drops: Some(Arc::clone(&drops)),
    });
    if ledger.offer(5, 2, 1, 1, payload).is_err() || ledger.extra_room() != 0 {
        eprintln!("ledger review: replacement cap did not fill");
        return false;
    }
    let rejected = Arc::new(Pixels {
        bytes: vec![19, 20, 21, 255],
        drops: Some(Arc::clone(&drops)),
    });
    if !matches!(
        ledger.offer(5, 3, 1, 1, rejected),
        Err(OfferRefusal::Protocol(_))
    ) || drops.load(Ordering::SeqCst) != 1
    {
        eprintln!(
            "ledger review negative control: full extra cap took the request or kept its CPU bytes"
        );
        return false;
    }
    let retiring_drops = Arc::new(AtomicUsize::new(0));
    ledger.retire_key(5);
    if !matches!(
        ledger.offer(
            5,
            4,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![22, 23, 24, 255],
                drops: Some(Arc::clone(&retiring_drops))
            })
        ),
        Err(OfferRefusal::KeyRetiring)
    ) || retiring_drops.load(Ordering::SeqCst) != 1
    {
        eprintln!(
            "ledger review negative control: retiring-key refusal retained request CPU bytes"
        );
        return false;
    }
    events.clear();
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 5 }))
    {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger review: room-wake retirement timed out");
            return false;
        }
        thread::yield_now();
    }
    if wakes.load(Ordering::SeqCst) == 0 || ledger.extra_room() != 1 {
        eprintln!("ledger review negative control: returned capacity did not wake the producer");
        return false;
    }
    if ledger
        .offer(
            6,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![25, 26, 27, 255],
                drops: None,
            }),
        )
        .is_err()
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!(
            "ledger review: producer could not take after the capacity wake without a new edit"
        );
        return false;
    }

    // Upload completion must not end a still-delayed frame pin. Negative control: conflating the
    // upload and frame tokens releases the retiring key before the reader has completed.
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger review: split-token ledger start failed: {error}");
            return false;
        }
    };
    if ledger
        .offer(
            7,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![31, 32, 33, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 7, 1, &mut events)
        || ledger.commit(7, 1).is_err()
    {
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    let (mut reader, ticket) = match begin_ledger_reader(&ledger, 7, Duration::from_secs(5), false)
    {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("ledger review: delayed frame reader setup failed: {error}");
            return false;
        }
    };
    if ledger
        .offer(
            7,
            2,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![34, 35, 36, 255],
                drops: None,
            }),
        )
        .is_err()
        || !wait_ledger_prepared(context, &ledger, 7, 2, &mut events)
        || ledger.stats().live_pins != 1
        || ledger.stats().in_flight != 0
    {
        eprintln!("ledger review negative control: upload completion ended the building frame pin");
        return false;
    }
    if ledger.commit(7, 2).is_err() {
        eprintln!("ledger review: completed replacement did not commit");
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    if !adopted.is_empty()
        || !ledger.has_committed_or_active(7)
        || ledger.stats().live_pins != 1
        || ledger.stats().retired != 0
    {
        eprintln!("ledger review: open ticket did not defer replacement adoption");
        return false;
    }
    if ticket.prepare_submit(&mut reader).is_err() {
        eprintln!("ledger review: delayed frame ticket could not submit");
        return false;
    }
    adopted.clear();
    ledger.adopt(1, &mut adopted);
    if adopted != [(7, 2)] || ledger.stats().live_pins != 1 || ledger.stats().retired != 1 {
        eprintln!("ledger review: closed ticket did not adopt replacement with old pin retained");
        return false;
    }
    if reader.commit().is_err() || ticket.submitted().is_err() {
        eprintln!("ledger review: delayed frame token submission failed");
        return false;
    }
    events.clear();
    ledger.retire_key(7);
    ledger.pump(&mut events);
    if ledger.stats().tickets_submitted_pending != 1
        || ledger.stats().live_pins != 1
        || ledger.stats().retired == 0
        || events
            .iter()
            .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 7 }))
    {
        eprintln!("ledger review negative control: upload completion ended the pending frame pin");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(7);
    while ledger.stats().tickets_submitted_pending != 0 && Instant::now() < until {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 7 }))
    {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger review: frame completion did not finish retirement");
            return false;
        }
        thread::yield_now();
    }
    if !matches!(
        ledger.shutdown(Instant::now() + Duration::from_secs(3)),
        LedgerCleanup::Proven
    ) {
        eprintln!("ledger review: split-token cleanup proof failed");
        return false;
    }
    true
}

/// A key that counts how often it is compared, so the cost of resolving many keys in one ticket is measured in
/// comparisons, not seconds.
static KEY_COMPARISONS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug)]
struct CountedKey(u32);

impl std::hash::Hash for CountedKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl PartialEq for CountedKey {
    fn eq(&self, other: &Self) -> bool {
        KEY_COMPARISONS.fetch_add(1, Ordering::Relaxed);
        self.0 == other.0
    }
}

impl Eq for CountedKey {}

/// CK-113's defect found by CK-116: `FrameTicket::resolve` scanned the ticket's pins once per distinct key, so resolving
/// a frame's `n` textures cost O(n^2) key comparisons. With `n` distinct shown textures resolved twice each in one ticket
/// the comparisons must stay linear (a small constant per resolve), and each revision is pinned once.
pub(super) fn verify_ledger_resolves_many_keys_linearly(context: &Arc<MetalContext>) -> bool {
    const KEYS: u32 = 1500;
    let ledger = match TextureLedger::<CountedKey>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits {
            max_extra_revisions: 16,
            max_adoptions_per_frame: 4096,
        },
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger scale: start failed: {error}");
            return false;
        }
    };
    let until = Instant::now() + Duration::from_secs(40);
    let mut events = Vec::new();
    let (mut next, mut committed) = (0_u32, 0_u32);
    while committed < KEYS {
        while next < KEYS && ledger.room() > 0 {
            let pixels = Arc::new(Pixels {
                bytes: vec![1, 2, 3, 255],
                drops: None,
            });
            if ledger.offer(CountedKey(next), 1, 1, 1, pixels).is_err() {
                break;
            }
            next += 1;
        }
        events.clear();
        ledger.pump(&mut events);
        for event in &events {
            if let LedgerEvent::Prepared { key, revision } = event {
                if ledger.commit(*key, *revision).is_err() {
                    eprintln!("ledger scale: commit refused");
                    return false;
                }
                committed += 1;
            }
        }
        if Instant::now() >= until {
            eprintln!("ledger scale: only {committed} of {KEYS} revisions committed in time");
            return false;
        }
        thread::yield_now();
    }
    let mut adopted = Vec::new();
    ledger.adopt(4096, &mut adopted);
    if adopted.len() != KEYS as usize {
        eprintln!("ledger scale: {} of {KEYS} adopted", adopted.len());
        return false;
    }
    let ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger scale: begin_frame: {error:?}");
            return false;
        }
    };
    KEY_COMPARISONS.store(0, Ordering::Relaxed);
    for _ in 0..2 {
        for key in 0..KEYS {
            if ticket.resolve(CountedKey(key)).is_none() {
                eprintln!("ledger scale: key {key} did not resolve");
                return false;
            }
        }
    }
    let comparisons = KEY_COMPARISONS.load(Ordering::Relaxed);
    let pins = ledger.stats().live_pins;
    if ticket.discarded().is_err() {
        eprintln!("ledger scale: the ticket could not be discarded");
        return false;
    }
    // A scan of the pins compares about KEYS * KEYS / 2 = 1.1 million times; a hashed membership test a few per resolve.
    let bound = 24 * 2 * KEYS as usize;
    if pins != KEYS as usize || comparisons > bound {
        eprintln!(
            "ledger scale: {pins} live pins (want {KEYS}); {comparisons} key comparisons (bound {bound})"
        );
        return false;
    }
    println!(
        "ledger scale: {KEYS} distinct keys resolved twice in one ticket with {comparisons} key comparisons"
    );
    true
}
