//! Job ordering (T04-T07), upload/commit/adoption transitions (T08-T13), and F1 failure tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The executor: T4, T5, T6, T7
// ---------------------------------------------------------------------------------------------

/// T4: jobs come out oldest first across resources, never two at once for one resource.
#[test]
fn t04_jobs_come_out_fifo_and_never_two_at_once_for_one_resource() {
    let service = service(Mode::Backend);
    let (a, b, c) = (create(&service), create(&service), create(&service));
    let first = service.take_job().expect("a");
    assert_eq!((first.key(), first.revision()), (a, 1));
    assert_eq!(status(&service, a).state, StatusState::Decoding);
    // A replacement of `a` while its job executes waits for it; `b` and `c` go first.
    assert_eq!(replace(&service, a), 2);
    let second = service.take_job().expect("b");
    assert_eq!(second.key(), b);
    let third = service.take_job().expect("c");
    assert_eq!(third.key(), c);
    assert!(
        service.take_job().is_none(),
        "`a` has a job executing: its replacement waits"
    );
    // The completion releases the successor.
    service.complete(first.run());
    let successor = service.take_job().expect("a's replacement");
    assert_eq!((successor.key(), successor.revision()), (a, 2));
    service.complete(second.run());
    service.complete(third.run());
    service.complete(successor.run());
    teardown(&service);
}

/// T5: a current result waits for upload (`Backend`).
#[test]
fn t05_a_current_result_waits_for_upload_in_backend_mode() {
    let calls = Calls::default();
    let service = calls.service(Mode::Backend);
    let key = create(&service);
    let job = service.take_job().expect("a job");
    let output = job.run();
    assert!(output.is_ok());
    service.complete(output);
    assert_eq!(reserved(&service)[0], 0, "the job slot returned");
    assert_eq!(
        reserved(&service)[2],
        RESOURCE_METADATA_BYTES,
        "the job metadata returned"
    );
    assert_eq!(reserved(&service)[1], 16, "the revision holds the pixels");
    assert_eq!(status(&service, key).state, StatusState::Uploading);
    assert_eq!(
        calls.counts()[1],
        1,
        "the uploads wake: the queue went non-empty"
    );
    assert_eq!(service.queue_lengths()[1], 1);
    teardown(&service);
}

/// T10 (the revision waiting for upload): a request admitted while a finished revision waits for upload drops it at once.
#[test]
fn a_revision_waiting_for_upload_is_dropped_at_once_when_a_newer_request_is_admitted() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("revision 1 finishes");
    assert_eq!(reserved(&service)[1], 16, "revision 1 waits for upload");
    assert_eq!(service.queue_lengths()[1], 1);
    replace(&service, key); // revision 2
    assert_eq!(
        reserved(&service)[1],
        16,
        "revision 1's bytes returned at once; revision 2's source is held"
    );
    assert!(
        uploads(&service).is_empty(),
        "nothing is offered for the superseded revision"
    );
    step(&service).expect("revision 2 finishes");
    let offered = uploads(&service);
    assert_eq!(offered.iter().map(|u| u.revision).collect::<Vec<_>>(), [2]);
    drop(offered);
    teardown(&service);
}

/// T5 in `Headless`: shown `cpu_ready` at once; never `ready`; the pixels are dropped and their bytes returned.
#[test]
fn t05_headless_shows_cpu_ready_at_once_and_drops_the_pixels() {
    let service = service(Mode::Headless);
    let key = create(&service);
    step(&service).expect("the job");
    let report = status(&service, key);
    assert_eq!(report.state, StatusState::CpuReady);
    assert_eq!(
        report.shown,
        Some(ShownRevision {
            revision: 1,
            width: 2,
            height: 2
        }),
        "the dimensions stay"
    );
    assert_eq!(
        reserved(&service),
        [0, 0, RESOURCE_METADATA_BYTES],
        "the pixels' bytes are back"
    );
    assert!(uploads(&service).is_empty());
    // A replacement shows `cpu_ready` again, still never `ready`.
    replace(&service, key);
    step(&service).expect("the replacement job");
    assert_eq!(status(&service, key).state, StatusState::CpuReady);
    assert_eq!(status(&service, key).shown.map(|s| s.revision), Some(2));
    teardown(&service);
}

/// T6: a job for revision 1 completing after revision 2 was admitted is discarded; its bytes return at once and the
/// successor runs.
#[test]
fn t06_a_superseded_result_is_discarded_its_bytes_return_and_the_successor_runs() {
    let service = service(Mode::Backend);
    let key = create(&service);
    let job = service.take_job().expect("revision 1");
    let output = job.run();
    replace(&service, key); // revision 2 queued behind the executing job
    assert_eq!(reserved(&service)[1], 32, "both sources are held");
    service.complete(output);
    let report = status(&service, key);
    assert_eq!(
        report.state,
        StatusState::Pending,
        "revision 1 left no content, readiness or error"
    );
    assert_eq!(
        (report.shown, report.committed, report.error),
        (None, None, None)
    );
    assert_eq!(
        reserved(&service)[1],
        16,
        "revision 1's pixels returned at once"
    );
    assert!(uploads(&service).is_empty());
    let successor = service
        .take_job()
        .expect("revision 2 is released by the discard");
    assert_eq!(successor.revision(), 2);
    service.complete(successor.run());
    assert_eq!(uploads(&service).len(), 1);
    teardown(&service);
}

/// T6: a result arriving after the resource began retiring is discarded, and the retirement then finishes.
#[test]
fn t06_a_result_for_a_retiring_resource_is_discarded_and_the_retirement_then_finishes() {
    let service = service(Mode::Headless);
    let key = create(&service);
    let job = service.take_job().expect("revision 1 executes");
    service
        .release(key)
        .expect("released: no reference, so retiring");
    let output = job.run();
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 1,
            finished: 0
        },
        "an executing job blocks it"
    );
    service.complete(output);
    assert!(
        service.retirement_pending(),
        "the discarded completion flagged retirement work"
    );
    assert_eq!(
        service.maintain(8),
        Maintained {
            started: 0,
            finished: 1
        }
    );
    assert_eq!(reserved(&service), [0, 0, 0], "everything came back");
    assert_eq!(service.status(key), Err(HandleError::Stale(key)));
    teardown(&service);
}

/// T7: a failed job records the error and changes neither the committed nor the shown revision.
#[test]
fn t07_a_failed_job_records_the_error_and_a_later_success_clears_it() {
    let service = service(Mode::Headless);
    let key = service
        .create_from_pixels(filled(&service, 2, 2, 255))
        .expect("admitted");
    step(&service).expect("revision 1 shows");
    // Revision 2: a colour above its alpha.
    let reservation = service.reserve_pixels(2, 2).expect("reserved");
    let bad = CpuPixels::premultiplied(reservation, [200, 0, 0, 100].repeat(4)).expect("length");
    service.replace_pixels(key, bad).expect("admitted");
    step(&service).expect("revision 2 fails");
    let report = status(&service, key);
    assert_eq!(
        report.state,
        StatusState::CpuReady,
        "the last good content stays shown"
    );
    assert_eq!(report.shown.map(|s| s.revision), Some(1));
    let error = report.error.expect("the error");
    assert_eq!(error.revision, 2);
    assert!(matches!(error.text, ErrorText::Stored(_)));
    assert!(reserved(&service)[2] >= RESOURCE_METADATA_BYTES + error.message().len() as u64);
    // Nothing retries on its own, and nothing is reported per frame.
    assert!(step(&service).is_none());
    // A later success clears the error (it is older than the new shown revision).
    replace(&service, key);
    step(&service).expect("revision 3");
    let report = status(&service, key);
    assert_eq!(
        (report.shown.map(|s| s.revision), report.error),
        (Some(3), None)
    );
    assert_eq!(
        reserved(&service)[2],
        RESOURCE_METADATA_BYTES,
        "the error's charge returned"
    );
    teardown(&service);
}

#[test]
fn an_error_text_is_cut_at_a_character_boundary_and_a_refused_charge_stores_a_fixed_text() {
    assert_eq!(truncate("héllo", 2), "h");
    assert_eq!(truncate("héllo", 3), "hé");
    assert_eq!(truncate("abc", 3), "abc");
    assert_eq!(truncate("", 0), "");
    let service = ResourceService::new(
        ResourceLimits {
            metadata_bytes: 1024 * 1024,
            ..ResourceLimits::DEFAULT
        },
        Mode::Headless,
    )
    .expect("a service");
    let key = create(&service);
    // Fill the metadata budget so the error charge is refused.
    let mut fillers = Vec::new();
    while let Ok(reservation) = service.shared.ledger.reserve(BudgetKind::MetadataBytes, 64) {
        fillers.push(reservation);
    }
    let long = "x".repeat(MAX_ERROR_BYTES + 100);
    service.upload_failed(key, 1, &long);
    let report = status(&service, key);
    let error = report.error.expect("an error");
    assert!(
        matches!(error.text, ErrorText::Fixed(_)),
        "no allocation, a fixed text"
    );
    assert!(error.message().contains("not stored"));
    drop(fillers);
    // With room, the text is stored cut to the bound.
    service.upload_failed(key, 1, &long);
    let error = status(&service, key).error.expect("an error");
    assert_eq!(error.message().len(), MAX_ERROR_BYTES);
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// The backend side: T8 to T13
// ---------------------------------------------------------------------------------------------

/// T8: uploads are taken oldest first, at most `limit`, and the resource is `uploading`.
#[test]
fn t08_uploads_are_taken_fifo_up_to_the_limit() {
    let service = service(Mode::Backend);
    let keys: Vec<_> = (0..3).map(|_| create(&service)).collect();
    while step(&service).is_some() {}
    let mut out = Vec::new();
    assert_eq!(service.take_uploads(&mut out, 2), 2);
    assert_eq!(out.iter().map(|u| u.key).collect::<Vec<_>>(), keys[..2]);
    assert_eq!(service.take_uploads(&mut out, 8), 1);
    assert_eq!(out[2].key, keys[2]);
    assert_eq!(service.take_uploads(&mut out, 8), 0);
    assert!(
        out.iter()
            .all(|u| u.revision == 1 && u.pixels.revision() == 1)
    );
    assert_eq!(status(&service, keys[0]).state, StatusState::Uploading);
    assert_eq!(
        reserved(&service)[1],
        48,
        "the backend's Arcs hold the bytes"
    );
    drop(out);
    assert_eq!(reserved(&service)[1], 0, "dropping them returns the bytes");
    teardown(&service);
}

/// T9: a current, taken revision commits; it is committed, not shown.
#[test]
fn t09_commit_makes_the_revision_committed_but_not_shown_until_adopted() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("the job");
    let upload = uploads(&service).pop().expect("a finished revision");
    assert_eq!(
        service.try_commit(key, upload.revision),
        CommitOutcome::Committed
    );
    let report = status(&service, key);
    assert_eq!((report.committed, report.shown), (Some(1), None));
    assert_eq!(
        report.state,
        StatusState::Uploading,
        "committed is not shown"
    );
    // T12: the acknowledgement makes it shown and ready.
    service.adopted(key, 1);
    let report = status(&service, key);
    assert_eq!(report.state, StatusState::Ready);
    assert_eq!(
        report.shown,
        Some(ShownRevision {
            revision: 1,
            width: 2,
            height: 2
        })
    );
    drop(upload);
    teardown(&service);
}

/// T10: a request admitted before the commit makes it rejected.
#[test]
fn t10_a_request_admitted_before_the_commit_makes_it_rejected() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("revision 1");
    let upload = uploads(&service).pop().expect("taken by the backend");
    replace(&service, key); // revision 2, admitted before the commit
    assert_eq!(service.try_commit(key, 1), CommitOutcome::Rejected);
    let report = status(&service, key);
    assert_eq!(
        (report.committed, report.shown, report.requested),
        (None, None, 2)
    );
    drop(upload); // the backend retires its prepared revision and drops its bytes
    // A revision that was never taken, or an unknown one, is rejected too.
    assert_eq!(service.try_commit(key, 2), CommitOutcome::Rejected);
    assert_eq!(service.try_commit(key, 99), CommitOutcome::Rejected);
    teardown(&service);
}

/// T11: a request admitted after the commit is a later replacement; the committed revision stays committed, becomes
/// shown on adoption, and the new one proceeds.
#[test]
fn t11_a_request_admitted_after_the_commit_leaves_it_committed_and_proceeds() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("revision 1");
    let first = uploads(&service).pop().expect("revision 1 taken");
    assert_eq!(service.try_commit(key, 1), CommitOutcome::Committed);
    assert_eq!(replace(&service, key), 2);
    let report = status(&service, key);
    assert_eq!(
        (report.committed, report.requested),
        (Some(1), 2),
        "1 stays committed"
    );
    service.adopted(key, 1);
    let report = status(&service, key);
    assert_eq!(
        (report.state, report.shown.map(|s| s.revision)),
        (StatusState::Ready, Some(1))
    );
    step(&service).expect("revision 2 proceeds");
    let second = uploads(&service).pop().expect("revision 2 taken");
    assert_eq!(service.try_commit(key, 2), CommitOutcome::Committed);
    service.adopted(key, 2);
    assert_eq!(status(&service, key).shown.map(|s| s.revision), Some(2));
    drop((first, second));
    teardown(&service);
}

/// T12: an acknowledgement for anything but the current committed revision is ignored.
#[test]
fn t12_an_acknowledgement_for_the_wrong_revision_is_ignored() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("revision 1");
    let upload = uploads(&service).pop().expect("taken");
    service.adopted(key, 1); // not committed yet
    assert_eq!(status(&service, key).shown, None);
    let _ = service.try_commit(key, 1);
    service.adopted(key, 7); // another revision
    assert_eq!(status(&service, key).shown, None);
    service.adopted(key, 1);
    assert_eq!(status(&service, key).shown.map(|s| s.revision), Some(1));
    service.adopted(key, 1); // again: nothing changes
    assert_eq!(status(&service, key).state, StatusState::Ready);
    drop(upload);
    teardown(&service);
}

/// T13: a failed upload of the current revision is recorded like a failed job; another revision's is ignored.
#[test]
fn t13_a_failed_upload_keeps_the_last_good_content_and_a_later_success_clears_the_error() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("revision 1");
    let first = uploads(&service).pop().expect("taken");
    let _ = service.try_commit(key, 1);
    service.adopted(key, 1);
    replace(&service, key);
    step(&service).expect("revision 2");
    let second = uploads(&service).pop().expect("revision 2 taken");
    service.upload_failed(key, 1, "not the current revision");
    assert_eq!(status(&service, key).error, None, "ignored");
    service.upload_failed(key, 2, "over the texture budget");
    drop(second); // the backend drops its Arc
    let report = status(&service, key);
    assert_eq!(report.state, StatusState::Ready, "revision 1 stays shown");
    assert_eq!(report.shown.map(|s| s.revision), Some(1));
    let error = report.error.expect("the error");
    assert_eq!(
        (error.revision, error.message()),
        (2, "over the texture budget")
    );
    assert_eq!(
        service.try_commit(key, 2),
        CommitOutcome::Rejected,
        "a failed upload does not commit"
    );
    // A later success clears it.
    replace(&service, key);
    step(&service).expect("revision 3");
    let third = uploads(&service).pop().expect("taken");
    let _ = service.try_commit(key, 3);
    service.adopted(key, 3);
    let report = status(&service, key);
    assert_eq!(
        (report.shown.map(|s| s.revision), report.error),
        (Some(3), None)
    );
    drop((first, third));
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Committed versus shown (F1)
// ---------------------------------------------------------------------------------------------

/// The stepped schedules of F1: an earlier shown revision (optional, 1x1), a committed one (3x2) awaiting its
/// acknowledgement, and a newer request that fails in its job or in `upload_failed`.
fn committed_then_failed(earlier_shown: bool, fails_in_upload: bool) {
    let service = service(Mode::Backend);
    let mut kept = Vec::new();
    let key = service
        .create_from_pixels(opaque(&service, 1, 1))
        .expect("admitted");
    let mut revision = 1;
    if earlier_shown {
        step(&service).expect("the earlier revision");
        kept.extend(backend_adopts(&service));
        revision += 1;
        service
            .replace_pixels(key, opaque(&service, 3, 2))
            .expect("admitted");
    }
    let committed = revision;
    // The candidate: finished, taken and committed, not yet acknowledged.
    step(&service).expect("the candidate");
    let candidate = uploads(&service).pop().expect("taken");
    assert_eq!(
        (
            candidate.revision,
            (candidate.pixels.width(), candidate.pixels.height())
        ),
        (committed, (if earlier_shown { (3, 2) } else { (1, 1) }))
    );
    assert_eq!(service.try_commit(key, committed), CommitOutcome::Committed);
    // The newer request fails.
    let failing = committed + 1;
    let reservation = service.reserve_pixels(4, 4).expect("reserved");
    let bad = CpuPixels::premultiplied(reservation, [9, 0, 0, 1].repeat(16)).expect("length");
    assert_eq!(service.replace_pixels(key, bad).expect("admitted"), failing);
    if fails_in_upload {
        // The job succeeds (valid pixels), the backend takes it and the upload fails.
        let reservation = service.reserve_pixels(4, 4).expect("reserved");
        let good = CpuPixels::premultiplied(reservation, vec![0; 64]).expect("length");
        service.replace_pixels(key, good).expect("admitted");
        step(&service).expect("the job of the replacement");
        let taken = uploads(&service).pop().expect("taken");
        service.upload_failed(key, taken.revision, "too big for the texture budget");
        kept.push(taken.pixels);
    } else {
        step(&service).expect("the failing job");
    }
    let report = status(&service, key);
    let error = report.error.expect("the newer request's error");
    assert!(error.revision > committed);
    assert_eq!(report.committed, Some(committed));
    if earlier_shown {
        // Before the acknowledgement: ready, and the shown size is the earlier revision's.
        assert_eq!(report.state, StatusState::Ready);
        assert_eq!(
            report.shown,
            Some(ShownRevision {
                revision: 1,
                width: 1,
                height: 1
            })
        );
    } else {
        assert_eq!(
            report.state,
            StatusState::Uploading,
            "no earlier shown revision, so uploading"
        );
        assert_eq!(report.shown, None);
    }
    // The acknowledgement: now the committed revision is shown; the error is newer, so it stays.
    service.adopted(key, committed);
    let report = status(&service, key);
    assert_eq!(report.state, StatusState::Ready);
    let (width, height) = if earlier_shown { (3, 2) } else { (1, 1) };
    assert_eq!(
        report.shown,
        Some(ShownRevision {
            revision: committed,
            width,
            height
        })
    );
    assert_eq!(
        report.error.as_ref().map(|e| e.revision),
        Some(error.revision)
    );
    drop((candidate, kept));
    teardown(&service);
}

/// T7, T12, F1: the review's worked case and its variants.
#[test]
fn f1_a_replacement_failing_in_its_job_after_a_commit_never_manufactures_an_adoption() {
    committed_then_failed(false, false);
    committed_then_failed(true, false);
}

/// T13, T12, F1.
#[test]
fn f1_a_replacement_failing_in_upload_failed_after_a_commit_never_manufactures_an_adoption() {
    committed_then_failed(false, true);
    committed_then_failed(true, true);
}
