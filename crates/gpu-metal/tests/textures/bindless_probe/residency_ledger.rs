use crate::{
    Arc, BindlessLimits, Duration, Instant, LedgerCleanup, LedgerEvent, LedgerLimits, MetalContext,
    Pixels, SpillSchedule, TextureLedger, TextureLimits, TextureWakes, begin_ledger_reader,
    spill_check, thread, wait_ledger_prepared,
};

#[expect(
    clippy::too_many_lines,
    reason = "the bindless regression checks exhaustion, membership ordering, slot reuse, pass bounds and unproven retention"
)]
pub(crate) fn verify_bindless_residency_ledger(context: &Arc<MetalContext>) -> bool {
    // A spare slot prepares normally; once occupied, exhaustion is transactional and retirement makes
    // the slot reusable only after committed removal and texture release.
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
            eprintln!("bindless ledger: start failed: {error}");
            return false;
        }
    };
    let baseline = context.native_live_objects();
    let commits_before_prepare = ledger.test_residency_commit_count().unwrap_or_default();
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
    if !wait_ledger_prepared(context, &ledger, 1, 1, &mut events)
        || ledger.stats().residency_commits_last_pass != 1
        || ledger.test_residency_commit_count() != Some(commits_before_prepare + 1)
        || context.native_live_objects().residency_members != baseline.residency_members + 1
    {
        eprintln!("bindless ledger: Prepared was emitted without a committed membership");
        return false;
    }
    events.clear();
    if ledger.commit(1, 1).is_err() {
        return false;
    }
    let mut adopted = Vec::new();
    ledger.adopt(1, &mut adopted);
    if adopted != [(1, 1)] {
        return false;
    }

    let before_exhaustion = context.native_live_objects();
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
    {
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        ledger.pump(&mut events);
        if events.iter().any(|event| matches!(event, LedgerEvent::UploadFailed { key: 2, revision: 1, reason } if reason == "bindless texture slots exhausted (1 in use, 1 configured)")) { break; }
        if Instant::now() >= deadline {
            eprintln!("bindless ledger: exhaustion event did not arrive");
            return false;
        }
        thread::yield_now();
    }
    if ledger.stats().active != 1
        || ledger.stats().prepared != 0
        || context.native_live_objects().textures != before_exhaustion.textures
        || context.native_live_objects().residency_members != before_exhaustion.residency_members
    {
        eprintln!(
            "bindless ledger: exhaustion changed the shown revision or leaked membership/texture"
        );
        return false;
    }
    let commits_before_retirement = ledger.test_residency_commit_count().unwrap_or_default();
    ledger.retire_key(1);
    let deadline = Instant::now() + Duration::from_secs(5);
    while ledger.stats().retired != 0 && Instant::now() < deadline {
        ledger.pump(&mut events);
        thread::yield_now();
    }
    let removed = context.native_live_objects();
    if ledger.stats().retired != 0
        || removed.last_residency_remove_order <= before_exhaustion.last_residency_remove_order
        || removed.last_texture_release_order <= removed.last_residency_remove_order
        || ledger.stats().residency_commits_last_pass > 1
        || ledger.test_residency_commit_count() != Some(commits_before_retirement + 1)
    {
        eprintln!(
            "bindless ledger: retirement did not commit removal before releasing the texture"
        );
        return false;
    }
    events.clear();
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
    {
        eprintln!("bindless ledger: retired slot was not reusable");
        return false;
    }
    if !matches!(
        ledger.shutdown(Instant::now() + Duration::from_secs(3)),
        LedgerCleanup::Proven
    ) {
        eprintln!("bindless ledger: exhaustion lifecycle cleanup failed");
        return false;
    }

    if let Err(error) = spill_check(context, SpillSchedule::AllQueuedFirst) {
        eprintln!("bindless spill: fixed schedule failed: {error}");
        return false;
    }
    if !matches!(
        spill_check(context, SpillSchedule::EarlySubmit),
        Err(error)
            if error
                == "precondition images_per_batch_max: expected 3, got 1 (batches_prepared=1, batches_submitted=1)"
    ) {
        eprintln!("bindless spill: early-submit control did not fail its named precondition");
        return false;
    }

    // An unproven direct ledger drop must retain its set, resident member and texture, just as
    // the presenter path retains its whole scene. Negative control: normal Drop detaches the set.
    let unproven = match TextureLedger::<u32>::start_bindless(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        BindlessLimits {
            texture_slots: 3,
            max_textures: 2,
            max_extra_revisions: 0,
        },
        128 * 1024 * 1024,
        0,
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("bindless unproven: start failed: {error}");
            return false;
        }
    };
    if unproven
        .offer(
            9,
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
    if !wait_ledger_prepared(context, &unproven, 9, 1, &mut events)
        || unproven.commit(9, 1).is_err()
    {
        return false;
    }
    let mut adopted = Vec::new();
    unproven.adopt(1, &mut adopted);
    let (mut reader, ticket) =
        match begin_ledger_reader(&unproven, 9, Duration::from_secs(5), false) {
            Ok(pair) => pair,
            Err(error) => {
                eprintln!("bindless unproven: reader failed: {error}");
                return false;
            }
        };
    if ticket.prepare_submit(&mut reader).is_err()
        || reader.commit().is_err()
        || ticket.submitted().is_err()
    {
        return false;
    }
    let retained = context.native_live_objects();
    if retained.residency_sets == 0
        || retained.residency_members == 0
        || retained.textures == 0
        || !matches!(
            unproven.shutdown(Instant::now() + Duration::from_millis(10)),
            LedgerCleanup::Unproven { .. }
        )
        || context.native_live_objects() != retained
    {
        eprintln!("bindless unproven: shutdown did not preserve pending resources");
        return false;
    }
    drop(unproven);
    if context.native_live_objects() != retained {
        eprintln!(
            "bindless unproven: dropping the ledger detached or released residency resources"
        );
        return false;
    }
    drop(reader);
    true
}
