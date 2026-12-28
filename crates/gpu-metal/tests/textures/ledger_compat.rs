//! Compatibility-slot exhaustion, hold, and separate completion/retirement ledger checks.

use super::{
    Arc, BindlessLimits, Condvar, Duration, Instant, LedgerCleanup, LedgerEvent, LedgerLimits,
    MetalContext, Mutex, OfferRefusal, Pixels, TextureLedger, TextureLimits, TextureWakes,
    begin_ledger_reader, ledger_charges_conserved, thread, wait_ledger_prepared,
};

/// CK-119 on CK-127's bindless ledger: a revision that cannot get a native texture slot fails like any other per-item resource
/// error, so when it is the marked compatibility key the ledger also reports `CompatUploadFailed` (the presenter's one `Failed`),
/// next to the ordinary `UploadFailed`; an unmarked key reports only the ordinary one.
pub(super) fn verify_ledger_compat_slot_exhaustion(context: &Arc<MetalContext>) -> bool {
    let pixels = |seed: u8| {
        Arc::new(Pixels {
            bytes: vec![seed, 2, 3, 255],
            drops: None,
        })
    };
    for (marked, expected, label) in [(true, 1_usize, "marked"), (false, 0, "unmarked")] {
        let ledger = match TextureLedger::<u32>::start_bindless(
            Arc::clone(context),
            TextureLimits::default(),
            LedgerLimits::default(),
            BindlessLimits {
                texture_slots: 2,
                max_textures: 1,
                max_extra_revisions: 0,
            },
            128 * 1024 * 1024,
            0,
            TextureWakes::default(),
            ck_gpu_metal::TextureTestHooks::default(),
        ) {
            Ok(ledger) => ledger,
            Err(error) => {
                eprintln!("compat slot exhaustion: {label}: start failed: {error}");
                return false;
            }
        };
        let mut events = Vec::new();
        if ledger.offer(1, 1, 1, 1, pixels(1)).is_err()
            || !wait_ledger_prepared(context, &ledger, 1, 1, &mut events)
            || ledger.commit(1, 1).is_err()
        {
            eprintln!("compat slot exhaustion: {label}: the first revision was not prepared");
            return false;
        }
        let mut adopted = Vec::new();
        ledger.adopt(1, &mut adopted);
        if adopted != [(1, 1)] {
            return false;
        }
        // The slots are used up: the second key's upload fails when it would get its slot.
        if marked {
            ledger.set_compat_key(Some(2));
        }
        events.clear();
        if ledger.offer(2, 1, 1, 1, pixels(4)).is_err() {
            return false;
        }
        let until = Instant::now() + Duration::from_secs(5);
        while !events
            .iter()
            .any(|event| matches!(event, LedgerEvent::UploadFailed { key: 2, .. }))
        {
            ledger.pump(&mut events);
            if Instant::now() >= until {
                eprintln!("compat slot exhaustion: {label}: the failure never arrived");
                return false;
            }
            thread::yield_now();
        }
        ledger.pump(&mut events);
        let compat = events
            .iter()
            .filter(|event| matches!(event, LedgerEvent::CompatUploadFailed { key: 2, .. }))
            .count();
        let ordinary = events
            .iter()
            .filter(|event| matches!(event, LedgerEvent::UploadFailed { key: 2, reason, .. } if reason.contains("slots exhausted")))
            .count();
        if compat != expected
            || ordinary != 1
            || !matches!(
                ledger.shutdown(Instant::now() + Duration::from_secs(3)),
                LedgerCleanup::Proven
            )
        {
            eprintln!(
                "compat slot exhaustion: {label}: expected {expected} compat and 1 ordinary failure, saw {compat} and {ordinary}"
            );
            return false;
        }
    }
    true
}

/// CK-119: the compatibility key's marking and failure classification, and the one-slot hold of the last image drawn.
#[expect(
    clippy::too_many_lines,
    reason = "the classification table and the hold's lifetime are one ordered ledger proof"
)]
pub(super) fn verify_ledger_compat_hold(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let pixel = || {
        Arc::new(Pixels {
            bytes: vec![1, 2, 3, 255],
            drops: None,
        })
    };
    // Classification: a forced per-item failure of key 1 is also `CompatUploadFailed` exactly when key 1 is the marked key
    // at the pump that sees it; the ordinary `UploadFailed` is always there.
    for (marked, cleared, expected, label) in [
        (Some(1_u32), false, 1_usize, "marked"),
        (None, false, 0, "never marked"),
        (Some(2), false, 0, "another key marked"),
        (Some(1), true, 0, "cleared before the pump"),
    ] {
        let ledger = match TextureLedger::<u32>::start_with_test_hooks(
            Arc::clone(context),
            TextureLimits::default(),
            LedgerLimits::default(),
            TextureWakes::default(),
            TextureTestHooks {
                force_estimate_at: Some((1, 1 << 50)),
                ..TextureTestHooks::default()
            },
        ) {
            Ok(ledger) => ledger,
            Err(error) => {
                eprintln!("compat hold: {label}: ledger start failed: {error}");
                return false;
            }
        };
        ledger.set_compat_key(marked);
        if ledger.offer(1, 1, 1, 1, pixel()).is_err() {
            eprintln!("compat hold: {label}: offer failed");
            return false;
        }
        if cleared {
            ledger.set_compat_key(None);
        }
        let mut events = Vec::new();
        let until = Instant::now() + Duration::from_secs(5);
        while !events
            .iter()
            .any(|event| matches!(event, LedgerEvent::UploadFailed { key: 1, .. }))
        {
            ledger.pump(&mut events);
            if Instant::now() >= until {
                eprintln!("compat hold: {label}: the failure never arrived");
                return false;
            }
            thread::yield_now();
        }
        ledger.pump(&mut events);
        let compat = events
            .iter()
            .filter(|event| matches!(event, LedgerEvent::CompatUploadFailed { key: 1, .. }))
            .count();
        let ordinary = events
            .iter()
            .filter(|event| matches!(event, LedgerEvent::UploadFailed { key: 1, .. }))
            .count();
        if compat != expected
            || ordinary != 1
            || !matches!(
                ledger.shutdown(Instant::now() + Duration::from_secs(3)),
                LedgerCleanup::Proven
            )
        {
            eprintln!(
                "compat hold: {label}: expected {expected} compat and 1 ordinary failure, saw {compat} and {ordinary}"
            );
            return false;
        }
    }

    // The hold.
    // Bind a real checker so the revision also has a native table slot; without a bindless
    // table, resolve_revision_slot correctly returns None before the hold changes.
    let mut events = Vec::new();
    let provider = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("compat hold: ledger start failed: {error}");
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
        || !wait_ledger_prepared(context, &provider, 90, 1, &mut events)
        || provider.commit(90, 1).is_err()
    {
        eprintln!("compat hold: checker provider did not prepare");
        return false;
    }
    let mut provider_adopted = Vec::new();
    provider.adopt(1, &mut provider_adopted);
    let checker_ticket = match provider.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("compat hold: checker ticket failed: {error:?}");
            return false;
        }
    };
    let Some(checker) = checker_ticket.resolve(90) else {
        eprintln!("compat hold: checker did not resolve");
        return false;
    };
    let ledger = match TextureLedger::<u32>::start_bindless(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        BindlessLimits {
            texture_slots: 8,
            max_textures: 4,
            max_extra_revisions: 1,
        },
        128 * 1024 * 1024,
        0,
        TextureWakes::default(),
        TextureTestHooks::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("compat hold: bindless ledger start failed: {error}");
            return false;
        }
    };
    if let Err(error) = ledger.test_bind_checker(&checker) {
        eprintln!("compat hold: checker binding failed: {error}");
        return false;
    }
    drop(checker);
    if checker_ticket.discarded().is_err() {
        eprintln!("compat hold: checker ticket did not close");
        return false;
    }
    for key in [1_u32, 2] {
        if ledger.offer(key, 1, 1, 1, pixel()).is_err()
            || !wait_ledger_prepared(context, &ledger, key, 1, &mut events)
        {
            eprintln!("compat hold: key {key} was not prepared");
            return false;
        }
    }
    if ledger.has_committed_or_active(1) {
        eprintln!("compat hold: a prepared revision counts as committed");
        return false;
    }
    if ledger.commit(1, 1).is_err() || ledger.commit(2, 1).is_err() {
        eprintln!("compat hold: commit failed");
        return false;
    }
    if !ledger.has_committed_or_active(1) || ledger.has_committed_or_active(3) {
        eprintln!("compat hold: a committed revision is not seen, or an unknown key is");
        return false;
    }
    let mut adopted = Vec::new();
    ledger.adopt(2, &mut adopted);
    if adopted.len() != 2 || !ledger.has_committed_or_active(1) {
        eprintln!("compat hold: adoption failed: {adopted:?}");
        return false;
    }
    // One slot: holding an unknown revision is refused and changes nothing.
    if ledger.hold_compat(9, 1).is_ok()
        || ledger.hold_compat(1, 7).is_ok()
        || ledger.compat_hold().is_some()
    {
        eprintln!("compat hold: an unknown revision was held");
        return false;
    }
    if ledger.hold_compat(1, 1).is_err()
        || ledger.hold_compat(1, 1).is_err()
        || ledger.compat_hold() != Some((1, 1))
        || ledger.stats().compat_held_revision != 1
    {
        eprintln!(
            "compat hold: the hold was not taken once: {:?}",
            ledger.stats()
        );
        return false;
    }
    // The key retires while its image is held: its retirement waits, and the held revision stays drawable.
    ledger.retire_key(1);
    ledger.pump(&mut events);
    events.clear();
    ledger.pump(&mut events);
    if events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 1 }))
    {
        eprintln!("compat hold: the held key was reported retired");
        return false;
    }
    {
        let Ok(ticket) = ledger.begin_frame() else {
            eprintln!("compat hold: no ticket");
            return false;
        };
        let live = ticket.resolve(1).is_some();
        let held = ticket.resolve_revision(1, 1).is_some();
        let wrong_revision = ticket.resolve_revision(1, 2).is_some();
        let not_held = ticket.resolve_revision(2, 1).is_some();
        if live || !held || wrong_revision || not_held || ticket.discarded().is_err() {
            eprintln!(
                "compat hold: resolution after retirement was live={live} held={held} wrong={wrong_revision} not_held={not_held}"
            );
            return false;
        }
    }
    // Holding the newer image releases the older one (at most one old revision is held), and the retirement is reported.
    if ledger.hold_compat(2, 1).is_err() || ledger.compat_hold() != Some((2, 1)) {
        eprintln!("compat hold: the newer image was not held");
        return false;
    }
    {
        let Ok(ticket) = ledger.begin_frame() else {
            eprintln!("compat hold: no ticket for changed-hold resolution");
            return false;
        };
        let slot_before_release = ticket.resolve_revision_slot(2, 1);
        let texture_before_release = ticket.resolve_revision(2, 1).is_some();
        ledger.release_compat_hold();
        let slot_after_release = ticket.resolve_revision_slot(2, 1);
        let texture_after_release = ticket.resolve_revision(2, 1).is_some();
        if slot_before_release.is_none()
            || !texture_before_release
            || slot_after_release.is_some()
            || texture_after_release
            || ticket.discarded().is_err()
        {
            eprintln!(
                "compat hold: changing the hold did not make repeated held lookups return None: slot {slot_before_release:?}->{slot_after_release:?}, texture {texture_before_release}->{texture_after_release}"
            );
            return false;
        }
    }
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 1 }))
    {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("compat hold: the released key was never reported retired");
            return false;
        }
        thread::yield_now();
    }
    // Releasing the hold lets the key it kept alive retire; the charges are conserved throughout.
    ledger.release_compat_hold();
    ledger.release_compat_hold();
    ledger.retire_key(2);
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 2 }))
    {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("compat hold: the unheld key was never reported retired");
            return false;
        }
        thread::yield_now();
    }
    if ledger.compat_hold().is_some()
        || ledger.stats().compat_held_revision != 0
        || !ledger_charges_conserved(&ledger.stats())
    {
        eprintln!(
            "compat hold: the hold or the charges were left: {:?}",
            ledger.stats()
        );
        return false;
    }
    matches!(
        ledger.shutdown(Instant::now() + Duration::from_secs(3)),
        LedgerCleanup::Proven
    ) && matches!(
        provider.shutdown(Instant::now() + Duration::from_secs(3)),
        LedgerCleanup::Proven
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "this regression orders independent upload and frame proofs around retirement"
)]
pub(super) fn verify_ledger_separate_completion_and_retirement(
    context: &Arc<MetalContext>,
) -> bool {
    use ck_gpu_metal::TextureTestHooks;
    let native_baseline = context.native_live_objects();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let ledger = match TextureLedger::<u32>::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        TextureWakes::default(),
        TextureTestHooks {
            block_after_texture: Some(Arc::clone(&gate)),
            block_after_texture_at: Some(2),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger separation: start failed: {error}");
            return false;
        }
    };
    let pixels = |value| {
        Arc::new(Pixels {
            bytes: vec![value, value, value, 255],
            drops: None,
        })
    };
    if ledger.offer(1, 1, 1, 1, pixels(11)).is_err() {
        eprintln!("ledger separation: baseline offer failed");
        return false;
    }
    let mut events = Vec::new();
    let until = Instant::now() + Duration::from_secs(5);
    while !events.iter().any(|event| {
        matches!(
            event,
            LedgerEvent::Prepared {
                key: 1,
                revision: 1
            }
        )
    }) {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger separation: baseline upload timed out");
            return false;
        }
        thread::yield_now();
    }
    if ledger.commit(1, 1).is_err() {
        eprintln!("ledger separation: baseline commit failed");
        return false;
    }
    let mut adopted = Vec::new();
    ledger.adopt(1, &mut adopted);
    if adopted != [(1, 1)] || ledger.offer(1, 2, 1, 1, pixels(21)).is_err() {
        eprintln!("ledger separation: replacement offer failed");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(5);
    // The test gate is after native allocation but before the upload stats count it.
    while context.native_live_objects().textures < native_baseline.textures + 2 {
        if Instant::now() >= until {
            eprintln!("ledger separation: replacement never reached its preparation gate");
            return false;
        }
        thread::yield_now();
    }
    let (mut reader, ticket) = match begin_ledger_reader(&ledger, 1, Duration::ZERO, false) {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("ledger separation: frame setup failed: {error}");
            return false;
        }
    };
    if ticket.prepare_submit(&mut reader).is_err()
        || reader.commit().is_err()
        || ticket.submitted().is_err()
    {
        eprintln!("ledger separation: frame submission failed");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(5);
    while reader.readback().is_err() {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger separation: frame completion timed out");
            return false;
        }
        thread::yield_now();
    }
    ledger.pump(&mut events);
    if ledger.stats().tickets_submitted_pending != 0
        || ledger.stats().live_pins != 0
        || ledger.stats().in_flight != 1
        || ledger.stats().active != 1
    {
        eprintln!("ledger separation: frame completion ended or hid the still-in-flight upload");
        return false;
    }

    // L13/L14: retire an active pinned revision and a gated in-flight replacement. Pump alone
    // releases both after the frame and upload proofs; no later commit/adopt/offer is needed.
    let (mutex, changed) = &*gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    ledger.retire_key(1);
    if !matches!(
        ledger.offer(1, 3, 1, 1, pixels(31)),
        Err(OfferRefusal::KeyRetiring)
    ) {
        eprintln!("ledger separation: retiring key admitted another offer");
        return false;
    }
    events.clear();
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 1 }))
    {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger separation: pump did not finish key retirement");
            return false;
        }
        thread::yield_now();
    }
    if ledger.stats().extra_revisions != 0
        || ledger.stats().baseline_charges != 0
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!("ledger separation: retirement charges or final proof failed");
        return false;
    }
    true
}
