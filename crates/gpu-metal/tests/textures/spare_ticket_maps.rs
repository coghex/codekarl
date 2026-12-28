//! Spare ticket-map reuse, oversized-map discard, and fixed-at-setup limit checks (CK-148).

use super::{
    Arc, BindlessLimits, Duration, Instant, LedgerEvent, LedgerLimits, MetalContext, Pixels,
    TextureLedger, TextureLimits, TextureWakes, thread,
};

/// Why a spare-map case did not pass: `Setup` is a protocol or native failure before the thing under test was exercised; `Assertion` is
/// the thing under test behaving other than required. A negative control counts only when it fails with an `Assertion`.
#[derive(Debug)]
enum CaseError {
    Setup(String),
    Assertion(String),
}

impl From<String> for CaseError {
    fn from(message: String) -> Self {
        Self::Setup(message)
    }
}

impl From<&str> for CaseError {
    fn from(message: &str) -> Self {
        Self::Setup(message.to_owned())
    }
}

impl std::fmt::Display for CaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Setup(message) => write!(f, "setup: {message}"),
            Self::Assertion(message) => write!(f, "assertion: {message}"),
        }
    }
}

fn assertion<T>(message: String) -> Result<T, CaseError> {
    Err(CaseError::Assertion(message))
}

/// Judges a negative control: it must fail with an assertion (not a setup error). Prints the reason it failed.
fn control_failed(label: &str, outcome: Result<(), CaseError>) -> bool {
    match outcome {
        Err(CaseError::Assertion(reason)) => {
            println!("spare control {label}: failed as required: {reason}");
            true
        }
        Err(CaseError::Setup(reason)) => {
            eprintln!("spare control {label}: failed in setup, not as required: {reason}");
            false
        }
        Ok(()) => {
            eprintln!("spare control {label}: passed, so it shows nothing");
            false
        }
    }
}

/// Which way a spare-map check ends its first ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpareEnding {
    Discarded,
    Submitted,
    NotCommitted,
}

/// A ledger for the ticket-map reuse checks: ordinary (handles) or bindless (slots), with `fault` switched on when given.
fn spare_ledger(
    context: &Arc<MetalContext>,
    bindless: bool,
    fault: Option<ck_gpu_metal::SpareFault>,
) -> Result<TextureLedger<u32>, String> {
    let limits = LedgerLimits {
        max_extra_revisions: 8,
        max_adoptions_per_frame: 16,
    };
    let ledger = if bindless {
        TextureLedger::<u32>::start_bindless(
            Arc::clone(context),
            TextureLimits::default(),
            limits,
            BindlessLimits {
                texture_slots: 16,
                max_textures: 8,
                max_extra_revisions: 4,
            },
            128 * 1024 * 1024,
            0,
            TextureWakes::default(),
            ck_gpu_metal::TextureTestHooks::default(),
        )
    } else {
        TextureLedger::<u32>::start(
            Arc::clone(context),
            TextureLimits::default(),
            limits,
            TextureWakes::default(),
        )
    }
    .map_err(|error| format!("start: {error}"))?;
    if let Some(fault) = fault {
        ledger.test_spare_fault(fault);
    }
    Ok(ledger)
}

/// Uploads, commits and adopts one revision of `key`.
fn spare_upload(
    ledger: &TextureLedger<u32>,
    key: u32,
    revision: u64,
    color: u8,
) -> Result<(), String> {
    ledger
        .offer(
            key,
            revision,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![color, color, color, 255],
                drops: None,
            }),
        )
        .map_err(|error| format!("offer {key}/{revision}: {error:?}"))?;
    let until = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    loop {
        ledger.pump(&mut events);
        if events.iter().any(|event| matches!(event, LedgerEvent::Prepared { key: found, revision: found_revision } if *found == key && *found_revision == revision)) {
            break;
        }
        if Instant::now() >= until {
            return Err(format!("{key}/{revision} was not prepared in time"));
        }
        thread::yield_now();
    }
    ledger
        .commit(key, revision)
        .map_err(|error| format!("commit {key}/{revision}: {error:?}"))?;
    let mut adopted = Vec::new();
    ledger.adopt(16, &mut adopted);
    if adopted.contains(&(key, revision)) {
        Ok(())
    } else {
        Err(format!("{key}/{revision} was not adopted: {adopted:?}"))
    }
}

/// Resolves `key` as the build does (the bindless slot path or the ordinary pinning path): whether it resolved, and on the bindless
/// path the revision it resolved to.
fn spare_resolve(
    ticket: &ck_gpu_metal::FrameTicket<'_, u32>,
    bindless: bool,
    key: u32,
) -> (bool, Option<u64>) {
    if bindless {
        match ticket.resolve_slot(key) {
            Some((_, revision)) => (true, Some(revision)),
            None => (false, None),
        }
    } else {
        (ticket.resolve(key).is_some(), None)
    }
}

/// Ends `ticket` (which resolved key 1 through `resolve`) the way `ending` says.
fn end_spare_ticket(
    ticket: ck_gpu_metal::FrameTicket<'_, u32>,
    ending: SpareEnding,
) -> Result<(), String> {
    if ending == SpareEnding::Discarded {
        return ticket
            .discarded()
            .map_err(|error| format!("discarded: {error:?}"));
    }
    let mut command = {
        let texture = ticket.resolve(1).ok_or("no texture to read")?;
        texture
            .test_reader(Duration::ZERO, false)
            .map_err(|error| error.to_string())?
    };
    ticket
        .prepare_submit(&mut command)
        .map_err(|error| format!("prepare_submit: {error:?}"))?;
    if ending == SpareEnding::Submitted {
        if command.commit().is_err() {
            return Err("the command buffer did not commit".to_owned());
        }
        ticket
            .submitted()
            .map_err(|error| format!("submitted: {error:?}"))
    } else {
        ticket
            .not_committed()
            .map_err(|error| format!("not_committed: {error:?}"))
    }
}

/// Frame 1 resolves keys 1 and 2 and ends; key 2 then adopts a new revision; frame 2 must resolve key 2 to it. With `fault` set the
/// case must fail (its negative control).
fn spare_reuse_case(
    context: &Arc<MetalContext>,
    bindless: bool,
    ending: SpareEnding,
    fault: Option<ck_gpu_metal::SpareFault>,
) -> Result<(), CaseError> {
    let ledger = spare_ledger(context, bindless, fault)?;
    ledger
        .set_spare_limit(8)
        .map_err(|error| format!("set_spare_limit: {error:?}"))?;
    spare_upload(&ledger, 1, 1, 10)?;
    spare_upload(&ledger, 2, 1, 20)?;
    let first = ledger
        .begin_frame()
        .map_err(|e| format!("begin 1: {e:?}"))?;
    for key in [1, 2] {
        if !spare_resolve(&first, bindless, key).0 {
            return Err(CaseError::Setup(format!(
                "frame 1 could not resolve key {key}"
            )));
        }
    }
    end_spare_ticket(first, ending)?;
    let stats = ledger.stats();
    if stats.spare_ticket_entries != 0 || stats.spare_ticket_capacity < 2 {
        return assertion(format!(
            "after {ending:?} the spares hold {} entries with capacity {}",
            stats.spare_ticket_entries, stats.spare_ticket_capacity
        ));
    }
    spare_upload(&ledger, 2, 2, 30)?;
    let second = ledger
        .begin_frame()
        .map_err(|e| format!("begin 2: {e:?}"))?;
    let (resolved, revision) = spare_resolve(&second, bindless, 2);
    if !resolved || (bindless && revision != Some(2)) {
        return assertion(format!(
            "frame 2 resolved key 2 to {revision:?} (resolved: {resolved}), not its new revision"
        ));
    }
    second
        .discarded()
        .map_err(|error| format!("discarded 2: {error:?}"))?;
    spare_shutdown(&ledger);
    Ok(())
}

/// Frame 1 resolves keys 1 and 2 and is dropped without an ending: the maps came back cleared and the failure is preserved (no
/// frame 2: the ledger is ended and the check does not reopen it).
fn spare_dropped_case(
    context: &Arc<MetalContext>,
    bindless: bool,
    fault: Option<ck_gpu_metal::SpareFault>,
) -> Result<(), CaseError> {
    let ledger = spare_ledger(context, bindless, fault)?;
    ledger
        .set_spare_limit(8)
        .map_err(|error| format!("set_spare_limit: {error:?}"))?;
    spare_upload(&ledger, 1, 1, 10)?;
    spare_upload(&ledger, 2, 1, 20)?;
    let first = ledger
        .begin_frame()
        .map_err(|e| format!("begin 1: {e:?}"))?;
    for key in [1, 2] {
        if !spare_resolve(&first, bindless, key).0 {
            return Err(CaseError::Setup(format!(
                "frame 1 could not resolve key {key}"
            )));
        }
    }
    drop(first);
    let stats = ledger.stats();
    if stats.spare_ticket_entries != 0 || stats.spare_ticket_capacity < 2 {
        return assertion(format!(
            "after a drop the spares hold {} entries with capacity {}",
            stats.spare_ticket_entries, stats.spare_ticket_capacity
        ));
    }
    if stats.tickets_uncertain != 1 {
        return assertion(format!(
            "{} uncertain tickets, want 1",
            stats.tickets_uncertain
        ));
    }
    let mut events = Vec::new();
    ledger.pump(&mut events);
    let failures = events
        .iter()
        .filter(|event| matches!(event, LedgerEvent::GpuFailure { message } if message.contains("frame ticket dropped without an explicit outcome")))
        .count();
    if failures != 1 {
        return assertion(format!("{failures} drop failures in {events:?}, want 1"));
    }
    match ledger.begin_frame() {
        Err(ck_gpu_metal::LedgerError::Ended) => Ok(()),
        Err(error) => assertion(format!("begin_frame after the drop: {error:?}")),
        Ok(_) => assertion("begin_frame after the drop was accepted".to_owned()),
    }
}

/// Proves and releases a ledger a check is done with (its outcome is not the check's).
fn spare_shutdown(ledger: &TextureLedger<u32>) {
    let _ = ledger.shutdown(Instant::now() + Duration::from_secs(5));
}

/// The capacity the standard map allocates for `entries`.
fn capacity_for(entries: usize) -> usize {
    std::collections::HashMap::<u32, Option<u64>>::with_capacity(entries).capacity()
}

/// Opens a ticket on `ledger`, resolves `count` keys it does not know (each caches `None`) and discards it.
fn spare_unknown_frame(ledger: &TextureLedger<u32>, first: u32, count: u32) -> Result<(), String> {
    let ticket = ledger
        .begin_frame()
        .map_err(|error| format!("begin: {error:?}"))?;
    for key in first..first + count {
        if ticket.resolve(key).is_some() {
            return Err(format!("unknown key {key} resolved"));
        }
    }
    ticket
        .discarded()
        .map_err(|error| format!("discarded: {error:?}"))
}

pub(super) fn verify_spare_ticket_maps(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::SpareFault::{ExplicitOnly, SkipClear};
    for bindless in [false, true] {
        let path = if bindless { "bindless" } else { "ordinary" };
        for ending in [
            SpareEnding::Discarded,
            SpareEnding::Submitted,
            SpareEnding::NotCommitted,
        ] {
            if let Err(error) = spare_reuse_case(context, bindless, ending, None) {
                eprintln!("spare maps ({path}, {ending:?}): {error}");
                return false;
            }
            let label = format!("{path}/{ending:?}/SkipClear");
            if !control_failed(
                &label,
                spare_reuse_case(context, bindless, ending, Some(SkipClear)),
            ) {
                return false;
            }
        }
        if let Err(error) = spare_dropped_case(context, bindless, None) {
            eprintln!("spare maps ({path}, dropped): {error}");
            return false;
        }
        for fault in [SkipClear, ExplicitOnly] {
            let label = format!("{path}/dropped/{fault:?}");
            if !control_failed(&label, spare_dropped_case(context, bindless, Some(fault))) {
                return false;
            }
        }
    }
    println!("spare maps: reuse is cleared on every ending and its controls fail");
    true
}

fn spare_oversized_case(
    context: &Arc<MetalContext>,
    fault: Option<ck_gpu_metal::SpareFault>,
) -> Result<(), CaseError> {
    let ledger = spare_ledger(context, false, fault)?;
    ledger
        .set_spare_limit(4)
        .map_err(|error| format!("set_spare_limit: {error:?}"))?;
    spare_unknown_frame(&ledger, 100, 10)?;
    let oversized = ledger.stats().spare_ticket_capacity;
    if oversized != 0 {
        return assertion(format!("an oversized map was kept (capacity {oversized})"));
    }
    spare_unknown_frame(&ledger, 200, 2)?;
    let kept = ledger.stats().spare_ticket_capacity;
    if kept < 2 || kept > capacity_for(4) {
        return assertion(format!(
            "the small map's kept capacity {kept} is not within 2..={}",
            capacity_for(4)
        ));
    }
    // No limit set: nothing is kept after a frame that resolved any key.
    let unset = spare_ledger(context, false, None)?;
    spare_unknown_frame(&unset, 300, 3)?;
    let unset_capacity = unset.stats().spare_ticket_capacity;
    if unset_capacity != 0 {
        return assertion(format!("an unset ledger kept capacity {unset_capacity}"));
    }
    spare_shutdown(&ledger);
    spare_shutdown(&unset);
    Ok(())
}

pub(super) fn verify_spare_oversized_map_is_not_kept(context: &Arc<MetalContext>) -> bool {
    if let Err(error) = spare_oversized_case(context, None) {
        eprintln!("spare oversized: {error}");
        return false;
    }
    if !control_failed(
        "oversized/KeepOversized",
        spare_oversized_case(context, Some(ck_gpu_metal::SpareFault::KeepOversized)),
    ) {
        return false;
    }
    println!(
        "spare oversized: a map over the limit is dropped, a small one kept, and the control fails"
    );
    true
}

/// What the limit-fixed observation saw after the first setting (1,000) and a second attempt (4).
#[derive(Debug)]
struct SpareLimitSeen {
    /// The second `set_spare_limit(4)` was refused with `SpareLimitFixed`.
    second_refused: bool,
    /// The kept capacity after a frame of 2 unknown keys (within the lowered bound of 4) that took the warmed spare.
    small_frame_capacity: usize,
    /// The kept capacity after a frame of 10 unknown keys (over 4, within 1,000).
    ten_key_capacity: usize,
}

/// Sets the limit to 1,000, warms a spare with a 100-key frame, then tries to lower it to 4 and observes what the next frames keep.
/// An `Err` is a setup failure, never an outcome of the thing under test.
fn spare_limit_observe(
    context: &Arc<MetalContext>,
    fault: Option<ck_gpu_metal::SpareFault>,
) -> Result<SpareLimitSeen, String> {
    use ck_gpu_metal::LedgerError::SpareLimitFixed;
    let ledger = spare_ledger(context, false, fault)?;
    ledger
        .set_spare_limit(1000)
        .map_err(|error| format!("the first setting failed: {error:?}"))?;
    spare_unknown_frame(&ledger, 100, 100)?;
    let warmed = ledger.stats().spare_ticket_capacity;
    if warmed < capacity_for(100) {
        return Err(format!("the warm frame was not kept (capacity {warmed})"));
    }
    let second_refused = match ledger.set_spare_limit(4) {
        Ok(()) => false,
        Err(SpareLimitFixed) => true,
        Err(error) => return Err(format!("the second setting failed otherwise: {error:?}")),
    };
    spare_unknown_frame(&ledger, 300, 2)?;
    let small_frame_capacity = ledger.stats().spare_ticket_capacity;
    spare_unknown_frame(&ledger, 400, 10)?;
    let ten_key_capacity = ledger.stats().spare_ticket_capacity;
    spare_shutdown(&ledger);
    Ok(SpareLimitSeen {
        second_refused,
        small_frame_capacity,
        ten_key_capacity,
    })
}

/// The refusals that need no control: a setting after a frame, and with a ticket building, are refused and the limit in force
/// (0 here) is unchanged.
fn spare_limit_refusals(context: &Arc<MetalContext>) -> Result<(), CaseError> {
    use ck_gpu_metal::LedgerError::SpareLimitFixed;
    let used = spare_ledger(context, false, None)?;
    spare_unknown_frame(&used, 100, 0)?;
    if used.set_spare_limit(4) != Err(SpareLimitFixed) {
        return assertion("a setting after a frame was not refused".to_owned());
    }
    spare_unknown_frame(&used, 100, 2)?;
    if used.stats().spare_ticket_capacity != 0 {
        return assertion("a refused setting changed the limit in force".to_owned());
    }
    let building = spare_ledger(context, false, None)?;
    let ticket = building
        .begin_frame()
        .map_err(|error| format!("begin: {error:?}"))?;
    if building.set_spare_limit(4) != Err(SpareLimitFixed) {
        return assertion("a setting with a ticket building was not refused".to_owned());
    }
    ticket
        .discarded()
        .map_err(|error| format!("discarded: {error:?}"))?;
    spare_shutdown(&used);
    spare_shutdown(&building);
    Ok(())
}

pub(super) fn verify_spare_limit_is_fixed_at_setup(context: &Arc<MetalContext>) -> bool {
    // Normal: the second setting is refused, so the limit in force stays 1,000: a 2-key frame keeps the warmed allocation and a
    // 10-key frame (over 4) is kept too.
    let normal = match spare_limit_observe(context, None) {
        Ok(seen) => seen,
        Err(error) => {
            eprintln!("spare limit: setup failed: {error}");
            return false;
        }
    };
    println!("spare limit: observed {normal:?}");
    if !normal.second_refused
        || normal.small_frame_capacity < capacity_for(100)
        || normal.ten_key_capacity < 10
    {
        eprintln!("spare limit: the limit was not fixed at setup: {normal:?}");
        return false;
    }
    if let Err(error) = spare_limit_refusals(context) {
        eprintln!("spare limit: {error}");
        return false;
    }
    // Control: a setter that always applies lowers the limit to 4. Then the 2-key frame (within 4) keeps the warmed allocation, whose
    // capacity is above the standard map's for 4 entries (the r4 witness), and the 10-key frame (over 4) drops the map. A setup error
    // is not that outcome.
    let faulty = match spare_limit_observe(context, Some(ck_gpu_metal::SpareFault::AlwaysApply)) {
        Ok(seen) => seen,
        Err(error) => {
            eprintln!("spare limit: the control failed in setup, not as required: {error}");
            return false;
        }
    };
    println!("spare limit: AlwaysApply control observed {faulty:?}");
    let witness = !faulty.second_refused
        && faulty.small_frame_capacity > capacity_for(4)
        && faulty.ten_key_capacity == 0;
    if !witness {
        eprintln!(
            "spare limit: the control did not show the retained-capacity witness (want not refused, small-frame capacity over {}, ten-key capacity 0): {faulty:?}",
            capacity_for(4)
        );
        return false;
    }
    println!(
        "spare limit: fixed at setup, every later call refused, and the control shows its witness (capacity {} kept under a limit of 4, over {})",
        faulty.small_frame_capacity,
        capacity_for(4)
    );
    true
}
