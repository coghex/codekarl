//! Bindless table spill scheduling, probe verification and ledger charge-cap checks.

use super::{
    Arc, AtomicI32, BindlessLimits, BindlessProbe, Condvar, Duration, Instant, LedgerCleanup,
    LedgerEvent, LedgerLimits, MetalContext, Mutex, OfferRefusal, Ordering, Pixels, TextureLedger,
    TextureLimits, TextureWakes, thread, wait_ledger_prepared,
};

#[derive(Clone, Copy)]
pub(super) enum SpillSchedule {
    AllQueuedFirst,
    EarlySubmit,
}

fn spill_precondition(stats: &ck_gpu_metal::TextureStats) -> Result<(), String> {
    if stats.batches_prepared == 1
        && stats.batches_submitted == 1
        && stats.images_per_batch_max == 3
    {
        Ok(())
    } else {
        Err(format!(
            "precondition images_per_batch_max: expected 3, got {} (batches_prepared={}, batches_submitted={})",
            stats.images_per_batch_max, stats.batches_prepared, stats.batches_submitted
        ))
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the deterministic spill schedules verify bounded commits and their negative control"
)]
pub(super) fn spill_check(
    context: &Arc<MetalContext>,
    schedule: SpillSchedule,
) -> Result<(), String> {
    // A small injected budget makes overflow deterministic in both debug and release profiles.
    // The production budget is 1,024; this exercises the same pump path with three ready uploads
    // and a test limit of two, so a debug_assert-wrapped take cannot pass unnoticed in release.
    let completion_gate = Arc::new(AtomicI32::new(0));
    let initially_released = matches!(schedule, SpillSchedule::EarlySubmit);
    let worker_gate = Arc::new((Mutex::new(initially_released), Condvar::new()));
    let ledger = TextureLedger::<u32>::start_bindless(
        Arc::clone(context),
        TextureLimits::default(),
        LedgerLimits::default(),
        BindlessLimits {
            texture_slots: 5,
            max_textures: 4,
            max_extra_revisions: 0,
        },
        128 * 1024 * 1024,
        0,
        TextureWakes::default(),
        ck_gpu_metal::TextureTestHooks {
            completion_gate: Some(Arc::clone(&completion_gate)),
            residency_change_budget: Some(2),
            block_worker: Some(Arc::clone(&worker_gate)),
            ..ck_gpu_metal::TextureTestHooks::default()
        },
    )
    .map_err(|error| format!("start failed: {error}"))?;
    let commits_before_spill = ledger.test_residency_commit_count().unwrap_or_default();

    let validation = match schedule {
        SpillSchedule::AllQueuedFirst => (|| {
            for key in 10..13 {
                offer_spill_item(&ledger, key)?;
            }
            open_spill_worker(&worker_gate);

            let mut ignored = Vec::new();
            let submit_deadline = Instant::now() + Duration::from_secs(5);
            while ledger.upload_stats().batches_submitted == 0 && Instant::now() < submit_deadline {
                ledger.pump(&mut ignored);
                thread::yield_now();
            }
            let before_completion = ledger.upload_stats();
            spill_precondition(&before_completion)?;

            completion_gate.store(1, Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ledger.completion_arrived_unpolled() && Instant::now() < deadline {
                thread::yield_now();
            }
            if !ledger.completion_arrived_unpolled() {
                return Err("gated completion timed out".to_owned());
            }

            let mut prepared = Vec::new();
            let more = ledger.pump(&mut prepared);
            let first_pass = ledger.stats();
            if !more
                || prepared.len() != 2
                || first_pass.residency_changes_last_pass != 2
                || first_pass.residency_commits_last_pass != 1
                || ledger.test_residency_commit_count() != Some(commits_before_spill + 1)
            {
                return Err(format!(
                    "first pass expected two changes and one commit, events={}, stats={first_pass:?}",
                    prepared.len()
                ));
            }
            let more = ledger.pump(&mut prepared);
            let second_pass = ledger.stats();
            if more
                || prepared.len() != 3
                || second_pass.residency_changes_last_pass != 1
                || second_pass.residency_commits_last_pass != 1
                || ledger.test_residency_commit_count() != Some(commits_before_spill + 2)
            {
                return Err(format!(
                    "second pass expected one remaining change and one commit, events={}, stats={second_pass:?}",
                    prepared.len()
                ));
            }
            Ok(())
        })(),
        SpillSchedule::EarlySubmit => (|| {
            offer_spill_item(&ledger, 10)?;
            let mut ignored = Vec::new();
            let submit_deadline = Instant::now() + Duration::from_secs(5);
            while ledger.upload_stats().batches_submitted == 0 && Instant::now() < submit_deadline {
                ledger.pump(&mut ignored);
                thread::yield_now();
            }
            let first_batch = ledger.upload_stats();
            if first_batch.batches_prepared != 1
                || first_batch.batches_submitted != 1
                || first_batch.images_per_batch_max != 1
            {
                return Err(format!(
                    "early-submit control did not establish a one-image first batch: {first_batch:?}"
                ));
            }
            offer_spill_item(&ledger, 11)?;
            offer_spill_item(&ledger, 12)?;
            spill_precondition(&first_batch)
        })(),
    };

    // Every exit path releases both test gates before asking the ledger for its proof.
    completion_gate.store(1, Ordering::SeqCst);
    open_spill_worker(&worker_gate);
    match ledger.shutdown(Instant::now() + Duration::from_secs(5)) {
        LedgerCleanup::Proven => validation,
        LedgerCleanup::Unproven { reason } => Err(format!(
            "cleanup was unproven after {validation:?}: {reason}"
        )),
    }
}

fn offer_spill_item(ledger: &TextureLedger<u32>, key: u32) -> Result<(), String> {
    ledger
        .offer(
            key,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![u8::try_from(key).expect("small key"), 2, 3, 255],
                drops: None,
            }),
        )
        .map_err(|_| format!("offer {key} was refused"))
}

pub(super) fn open_spill_worker(gate: &Arc<(Mutex<bool>, Condvar)>) {
    let (mutex, changed) = &**gate;
    *mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
}

pub(super) fn check_table_probe(
    context: &Arc<MetalContext>,
    ledger: &TextureLedger<u32>,
    library: &[u8],
    slot: u32,
    expected: [[u8; 4]; 8],
) -> bool {
    let ticket = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("bindless probe: frame ticket failed: {error:?}");
            return false;
        }
    };
    let Some(view) = ticket.bindless() else {
        eprintln!("bindless probe: frame ticket has no table view");
        return false;
    };
    let mut command = match BindlessProbe::new(context, view, library, false) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("bindless probe: command creation failed: {error}");
            return false;
        }
    };
    if command.submit().is_err() {
        eprintln!("bindless probe: command submission failed");
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let pixels = loop {
        if let Ok(pixels) = command.readback() {
            break Some(pixels);
        }
        if Instant::now() >= deadline {
            break None;
        }
        thread::yield_now();
    };
    if pixels.as_deref() != Some(expected.as_flattened()) || ticket.discarded().is_err() {
        eprintln!("bindless probe: table slot {slot} did not sample expected pixels");
        return false;
    }
    true
}

#[expect(
    clippy::too_many_lines,
    reason = "the charge-cap regression checks admission, retire-many and returned capacity"
)]
pub(super) fn verify_ledger_charge_cap(context: &Arc<MetalContext>) -> bool {
    let limits = LedgerLimits {
        max_extra_revisions: 2,
        max_adoptions_per_frame: 256,
    };
    let ledger = match TextureLedger::<u32>::start(
        Arc::clone(context),
        TextureLimits::default(),
        limits,
        TextureWakes::default(),
    ) {
        Ok(ledger) => ledger,
        Err(error) => {
            eprintln!("ledger cap: start failed: {error}");
            return false;
        }
    };
    let offer = |key, revision, byte| {
        ledger.offer(
            key,
            revision,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![byte, byte, byte, 255],
                drops: None,
            }),
        )
    };
    for (revision, byte) in [(1_u64, 1_u8), (2, 2), (3, 3)] {
        if offer(1, revision, byte).is_err() {
            eprintln!("ledger cap: baseline plus two extras were not admitted");
            return false;
        }
    }
    if ledger.extra_room() != 0 || !matches!(offer(1, 4, 4), Err(OfferRefusal::Protocol(_))) {
        eprintln!("ledger cap: full extra cap did not report protocol refusal");
        return false;
    }
    if offer(2, 1, 20).is_err()
        || ledger.stats().baseline_charges != 2
        || ledger.stats().extra_revisions != 2
    {
        eprintln!("ledger cap: baseline-only first load was refused at a full extra cap");
        return false;
    }
    // More baseline-only keys than the extra cap must remain admissible and retire without
    // consuming replacement capacity. Negative control: treating every Retired revision as an
    // extra would make these three keys exceed the cap of two.
    for (key, byte) in [(3, 23), (4, 24)] {
        if offer(key, 1, byte).is_err()
            || ledger.stats().baseline_charges + ledger.stats().extra_revisions
                != ledger.stats().in_flight
                    + ledger.stats().prepared
                    + ledger.stats().committed_waiting_for_boundary
                    + ledger.stats().active
                    + ledger.stats().retired
        {
            eprintln!(
                "ledger cap negative control: baseline-only key {key} violated charge conservation: {:?}",
                ledger.stats()
            );
            return false;
        }
    }
    let mut events = Vec::new();
    let mut adopted = Vec::new();
    for key in [2, 3, 4] {
        let prepared = wait_ledger_prepared(context, &ledger, key, 1, &mut events);
        let committed = prepared && ledger.commit(key, 1).is_ok();
        if !committed {
            eprintln!(
                "ledger cap: baseline-only key {key} did not prepare and commit: prepared={prepared}, stats={:?}, events={events:?}",
                ledger.stats()
            );
            return false;
        }
    }
    ledger.adopt(3, &mut adopted);
    let held = match ledger.begin_frame() {
        Ok(ticket) => ticket,
        Err(error) => {
            eprintln!("ledger cap: retire-many pin ticket failed: {error:?}");
            return false;
        }
    };
    for key in [2, 3, 4] {
        if held.resolve(key).is_none() {
            eprintln!("ledger cap: baseline-only key {key} did not become active");
            return false;
        }
    }
    for key in [2, 3, 4] {
        ledger.retire_key(key);
    }
    if ledger.stats().retired != 3 || ledger.stats().extra_revisions != 2 {
        eprintln!(
            "ledger cap negative control: pinned baseline retire-many changed extra charges: {:?}",
            ledger.stats()
        );
        return false;
    }
    // Negative control: counting all three Retired baseline revisions as extras would exceed cap 2.
    if held.discarded().is_err() {
        eprintln!("ledger cap: pinned baseline retire-many ticket did not discard");
        return false;
    }
    let until = Instant::now() + Duration::from_secs(5);
    while ![2, 3, 4].into_iter().all(|key| {
        events
            .iter()
            .any(|event| matches!(event, LedgerEvent::KeyRetired { key: found } if *found == key))
    }) {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger cap: baseline-only retire-many case stalled");
            return false;
        }
        thread::yield_now();
    }
    if ledger.stats().extra_revisions != 2
        || ledger.stats().baseline_charges != 1
        || ledger.stats().retired != 0
    {
        eprintln!("ledger cap: retirement created or consumed an extra charge");
        return false;
    }
    ledger.retire_key(1);
    events.clear();
    let until = Instant::now() + Duration::from_secs(5);
    while !events
        .iter()
        .any(|event| matches!(event, LedgerEvent::KeyRetired { key: 1 }))
    {
        ledger.pump(&mut events);
        if Instant::now() >= until {
            eprintln!("ledger cap: replacement capacity did not return on retirement");
            return false;
        }
        thread::yield_now();
    }
    if ledger.extra_room() != 2
        || !matches!(
            ledger.shutdown(Instant::now() + Duration::from_secs(3)),
            LedgerCleanup::Proven
        )
    {
        eprintln!("ledger cap: charge cleanup or shutdown proof failed");
        return false;
    }
    true
}
