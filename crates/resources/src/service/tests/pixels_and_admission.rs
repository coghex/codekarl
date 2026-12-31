//! CPU pixel validation, cross-service ownership, and T01-T03/T19 admission tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// CPU pixel sources
// ---------------------------------------------------------------------------------------------

#[test]
fn sides_up_to_8192_and_64_mib_are_accepted_and_anything_more_is_refused_before_any_reservation() {
    let service = service(Mode::Backend);
    for (width, height) in [(8192, 2048), (4096, 4096), (1, 8192), (8192, 1), (1, 1)] {
        let reservation = service.reserve_pixels(width, height).expect("accepted");
        assert_eq!(reservation.byte_len(), width as usize * height as usize * 4);
    }
    assert_eq!(
        reserved(&service),
        [0, 0, 0],
        "the reservations were dropped"
    );
    let before = service.stats();
    for (width, height) in [
        (8193, 1),
        (1, 8193),
        (0, 1),
        (1, 0),
        (8192, 2049),
        (8192, 8192),
        (u32::MAX, u32::MAX),
    ] {
        assert_eq!(
            service.reserve_pixels(width, height).unwrap_err(),
            AdmitError::TooLarge { width, height },
            "{width}x{height}"
        );
    }
    assert_eq!(
        service.stats().cpu_pixels,
        before.cpu_pixels,
        "no reservation was tried or counted"
    );
    teardown(&service);
}

#[test]
fn a_reservation_beyond_the_cpu_budget_is_refused_naming_the_numbers() {
    let service = service(Mode::Backend);
    let mut held = Vec::new();
    // 512 MiB / 64 MiB = 8 images at the decoder's limit.
    for _ in 0..8 {
        held.push(service.reserve_pixels(4096, 4096).expect("fits"));
    }
    let error = service.reserve_pixels(1, 1).unwrap_err();
    assert_eq!(
        error,
        AdmitError::Capacity {
            budget: BudgetKind::CpuPixelBytes,
            requested: 4,
            available: 0
        }
    );
    assert_eq!(service.stats().cpu_pixels.refusals, 1);
    drop(held);
    assert_eq!(reserved(&service), [0, 0, 0]);
    teardown(&service);
}

#[test]
fn a_wrong_buffer_length_is_refused_with_the_reservation_and_the_buffer_returned() {
    let service = service(Mode::Backend);
    let reservation = service.reserve_pixels(2, 2).expect("reserved");
    let error = CpuPixels::straight_alpha(reservation, vec![0; 15])
        .map(|_| ())
        .unwrap_err();
    assert_eq!((error.bytes.len(), error.expected), (15, 16));
    assert_eq!(
        reserved(&service)[1],
        16,
        "the reservation came back with the error"
    );
    let again = CpuPixels::premultiplied(error.reservation, vec![0; 16]).expect("fits now");
    assert_eq!((again.width(), again.height()), (2, 2));
    drop(again);
    assert_eq!(reserved(&service), [0, 0, 0]);
    teardown(&service);
}

/// T1, T4, T5: straight-alpha pixels are premultiplied in the job with the decoder's rule.
#[test]
fn straight_alpha_pixels_are_premultiplied_in_the_job_exactly_as_the_decoder_does() {
    let service = service(Mode::Backend);
    let reservation = service.reserve_pixels(4, 1).expect("reserved");
    let source = [
        [200, 100, 50, 127],
        [200, 100, 50, 128],
        [255, 255, 255, 0],
        [9, 8, 7, 255],
    ];
    let bytes: Vec<u8> = source.iter().flatten().copied().collect();
    let key = service
        .create_from_pixels(CpuPixels::straight_alpha(reservation, bytes).expect("length"))
        .expect("admitted");
    step(&service).expect("the job ran");
    let upload = uploads(&service).pop().expect("a finished revision");
    let expected: Vec<u8> = source
        .iter()
        .flat_map(|[r, g, b, a]| {
            if *a == 0 {
                [0, 0, 0, 0]
            } else {
                [
                    premultiply(*r, *a),
                    premultiply(*g, *a),
                    premultiply(*b, *a),
                    *a,
                ]
            }
        })
        .collect();
    assert_eq!(upload.pixels.pixels(), expected.as_slice());
    assert_eq!(
        &expected[0..4],
        &[100, 50, 25, 127],
        "(c * a + 127) / 255 at alpha 127"
    );
    assert_eq!(&expected[4..8], &[100, 50, 25, 128], "and at alpha 128");
    assert_eq!(
        &expected[8..12],
        &[0, 0, 0, 0],
        "a transparent pixel is all zeros"
    );
    assert_eq!((upload.pixels.key(), upload.pixels.revision()), (key, 1));
    drop(upload);
    teardown(&service);
}

#[test]
fn a_premultiplied_buffer_is_passed_through_byte_for_byte() {
    let service = service(Mode::Backend);
    let reservation = service.reserve_pixels(2, 1).expect("reserved");
    let bytes = vec![10, 5, 1, 100, 0, 0, 0, 0];
    let key = service
        .create_from_pixels(CpuPixels::premultiplied(reservation, bytes.clone()).expect("length"))
        .expect("admitted");
    step(&service).expect("the job ran");
    let upload = uploads(&service).pop().expect("a finished revision");
    assert_eq!(upload.pixels.pixels(), bytes.as_slice());
    assert_eq!((upload.key, upload.revision), (key, 1));
    drop(upload);
    teardown(&service);
}

/// T7: a premultiplied buffer with a colour above its alpha fails its job, naming the first such pixel.
#[test]
fn a_premultiplied_pixel_with_a_colour_above_its_alpha_fails_the_job_naming_its_position() {
    let service = service(Mode::Backend);
    let reservation = service.reserve_pixels(3, 2).expect("reserved");
    let mut bytes = vec![0; 3 * 2 * 4];
    bytes[4 * 4..4 * 4 + 4].copy_from_slice(&[10, 0, 0, 9]); // pixel 4 = (x 1, y 1)
    bytes[5 * 4..5 * 4 + 4].copy_from_slice(&[255, 0, 0, 1]); // a later one
    let key = service
        .create_from_pixels(CpuPixels::premultiplied(reservation, bytes).expect("length"))
        .expect("admitted");
    step(&service).expect("the job ran");
    let report = status(&service, key);
    assert_eq!(report.state, StatusState::Failed);
    let error = report.error.expect("an error");
    assert_eq!(error.revision, 1);
    assert!(error.message().contains("(1, 1)"), "{}", error.message());
    assert!(
        uploads(&service).is_empty(),
        "a failed revision is not offered"
    );
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Foreign reservations (F3), T19
// ---------------------------------------------------------------------------------------------

/// T19, F3: pixels reserved from another service are refused with their own reservation handed back.
#[test]
fn pixels_reserved_from_another_service_are_refused_and_handed_back_with_their_reservation() {
    for (a_limits, b_limits) in [
        (ResourceLimits::DEFAULT, ResourceLimits::DEFAULT),
        (limits(8, 8), ResourceLimits::DEFAULT),
    ] {
        let a = ResourceService::new(a_limits, Mode::Backend).expect("a");
        let b = ResourceService::new(b_limits, Mode::Backend).expect("b");
        assert_ne!(a.ledger_id(), b.ledger_id());
        let own = create(&b);
        let before = b.stats();
        let foreign = opaque(&a, 2, 2);
        let refused = b
            .create_from_pixels(foreign)
            .expect_err("a foreign reservation");
        assert_eq!(refused.error, AdmitError::ForeignReservation);
        assert_eq!(b.stats(), before, "B's counters are unchanged");
        let refused_again = b
            .replace_pixels(own, refused.pixels)
            .expect_err("foreign for a replacement too");
        assert_eq!(refused_again.error, AdmitError::ForeignReservation);
        assert_eq!(b.stats(), before);
        assert_eq!(reserved(&a)[1], 16, "A's reservation is still A's");
        drop(refused_again.pixels);
        assert_eq!(
            reserved(&a)[1],
            0,
            "A's budget returns exactly once when the caller drops them"
        );
        assert_eq!(b.stats(), before);
        teardown(&a);
        teardown(&b);
    }
}

#[test]
fn pixels_reserved_through_a_clone_of_the_service_are_accepted() {
    let service = service(Mode::Backend);
    let clone = service.clone();
    assert_eq!(service.ledger_id(), clone.ledger_id());
    let key = service
        .create_from_pixels(opaque(&clone, 2, 2))
        .expect("the same ledger");
    assert_eq!(
        service
            .replace_pixels(key, opaque(&clone, 2, 2))
            .expect("admitted"),
        2
    );
    teardown(&clone);
}

// ---------------------------------------------------------------------------------------------
// Admission: T1, T2, T3, T19
// ---------------------------------------------------------------------------------------------

/// T1: a created resource has revision 1 queued, is `pending`, and its charges are the pixels, one job slot and the
/// metadata of a resource and of a job.
#[test]
fn t01_create_queues_revision_one_and_charges_the_pixels_a_job_slot_and_the_metadata() {
    let service = service(Mode::Backend);
    let key = create(&service);
    let report = status(&service, key);
    assert_eq!(report.state, StatusState::Pending);
    assert_eq!(
        (report.requested, report.committed, report.shown),
        (1, None, None)
    );
    assert_eq!(
        reserved(&service),
        [1, 16, RESOURCE_METADATA_BYTES + JOB_METADATA_BYTES]
    );
    assert_eq!(service.queue_lengths(), [1, 0, 0, 0]);
    assert!(RESOURCE_METADATA_BYTES.is_multiple_of(64) && JOB_METADATA_BYTES.is_multiple_of(64));
    assert!(RESOURCE_METADATA_BYTES >= size_of::<ResourceState>() as u64);
    assert!(JOB_METADATA_BYTES >= (size_of::<Request>() + size_of::<JobOutput>()) as u64);
    teardown(&service);
}

/// T19: each of the registry, the job slots, the metadata and the CPU bytes is refused in turn with nothing changed, and
/// the caller gets the pixels (and their reservation) back.
#[test]
fn t19_each_refused_admission_changes_nothing_and_hands_the_pixels_back() {
    // Registry slots.
    let service = small(1, 8, Mode::Backend);
    let key = create(&service);
    let before = service.stats();
    let pixels = opaque(&service, 2, 2);
    let held = reserved(&service);
    let refused = service.create_from_pixels(pixels).expect_err("no slot");
    assert_eq!(refused.error, AdmitError::RegistryFull);
    assert_eq!(refused.pixels.width(), 2);
    drop(refused);
    let after = service.stats();
    assert_eq!(
        (after.jobs.reserved, after.metadata.reserved, after.registry),
        (
            before.jobs.reserved,
            before.metadata.reserved,
            before.registry
        ),
        "nothing changed (the caller's own 16 bytes were returned when it dropped them)"
    );
    assert_eq!(held[1], 32);
    assert_eq!(reserved(&service)[1], 16);
    let _ = key;
    teardown(&service);

    // Job slots.
    let service = small(8, 1, Mode::Backend);
    create(&service);
    let before = service.stats();
    let refused = service
        .create_from_pixels(opaque(&service, 2, 2))
        .expect_err("no job slot");
    assert_eq!(refused.error, AdmitError::JobsFull);
    drop(refused);
    let after = service.stats();
    assert_eq!(
        (after.jobs.reserved, after.metadata.reserved),
        (1, before.metadata.reserved)
    );
    assert_eq!(after.registry, before.registry);
    teardown(&service);

    // Metadata bytes: 1 MiB is the smallest budget.
    let service = ResourceService::new(
        ResourceLimits {
            metadata_bytes: 1024 * 1024,
            ..ResourceLimits::DEFAULT
        },
        Mode::Backend,
    )
    .expect("a service");
    let per_resource = RESOURCE_METADATA_BYTES + JOB_METADATA_BYTES;
    let fits = 1024 * 1024 / per_resource;
    for _ in 0..fits {
        create(&service);
    }
    let before = service.stats();
    let refused = service
        .create_from_pixels(opaque(&service, 1, 1))
        .expect_err("no metadata");
    assert!(
        matches!(
            refused.error,
            AdmitError::Capacity {
                budget: BudgetKind::MetadataBytes,
                ..
            }
        ),
        "{:?}",
        refused.error
    );
    drop(refused);
    let after = service.stats();
    assert_eq!(
        (after.jobs.reserved, after.metadata.reserved, after.registry),
        (
            before.jobs.reserved,
            before.metadata.reserved,
            before.registry
        )
    );
    teardown(&service);

    // CPU bytes: refused when the producer reserves, before it allocates anything.
    let service = service_with_full_cpu();
    assert!(matches!(
        service.reserve_pixels(1, 1),
        Err(AdmitError::Capacity {
            budget: BudgetKind::CpuPixelBytes,
            ..
        })
    ));
}

fn service_with_full_cpu() -> ResourceService {
    let service = ResourceService::new(
        ResourceLimits {
            cpu_pixel_bytes: 64 * 1024 * 1024,
            ..ResourceLimits::DEFAULT
        },
        Mode::Backend,
    )
    .expect("a service");
    let full = service.reserve_pixels(4096, 4096).expect("64 MiB");
    std::mem::forget(full);
    service
}

/// T2: a replacement of a queued request succeeds with the job budget full, drops the old pixels and passes the job slot.
#[test]
fn t02_replacing_a_queued_request_succeeds_with_the_job_budget_full() {
    let service = small(8, 1, Mode::Backend);
    let key = create(&service);
    assert_eq!(reserved(&service)[0], 1);
    let cpu_before = reserved(&service)[1];
    let revision = service
        .replace_pixels(key, opaque(&service, 3, 3))
        .expect("the slot passes to the new request");
    assert_eq!(revision, 2);
    assert_eq!(reserved(&service)[0], 1, "still one job slot");
    assert_eq!(
        reserved(&service)[1],
        36,
        "the old 16 bytes were returned and the new 36 are held (was {cpu_before})"
    );
    assert_eq!(
        service.queue_lengths()[0],
        1,
        "the queue position is the old one: one entry"
    );
    assert_eq!(status(&service, key).requested, 2);
    let (taken, taken_revision) = step(&service).expect("one job");
    assert_eq!((taken, taken_revision), (key, 2));
    assert!(step(&service).is_none(), "revision 1 never ran");
    teardown(&service);
}

/// T3: with none queued a replacement needs a job slot of its own.
#[test]
fn t03_replacing_with_none_queued_needs_a_job_slot() {
    let service = small(8, 1, Mode::Backend);
    let key = create(&service);
    let job = service.take_job().expect("revision 1 executes");
    // Nothing is queued now, and the one job slot is held by the executing job.
    let before = service.stats();
    let refused = service
        .replace_pixels(key, opaque(&service, 2, 2))
        .expect_err("no job slot");
    assert_eq!(refused.error, AdmitError::JobsFull);
    drop(refused);
    assert_eq!(service.stats().jobs.reserved, before.jobs.reserved);
    assert_eq!(
        status(&service, key).requested,
        1,
        "the revision did not advance"
    );
    service.complete(job.run());
    // The slot is back: now it succeeds.
    assert_eq!(replace(&service, key), 2);
    teardown(&service);
}

#[test]
fn a_replacement_needs_live_public_ownership_and_a_service_that_has_not_ended() {
    let service = service(Mode::Backend);
    let key = create(&service);
    let reference = service.retain(key).expect("retained");
    service.release(key).expect("released");
    let refused = service
        .replace_pixels(key, opaque(&service, 2, 2))
        .expect_err("stale");
    assert_eq!(refused.error, AdmitError::Handle(HandleError::Stale(key)));
    drop(refused);
    drop(reference);
    service.close();
    let refused = service
        .create_from_pixels(opaque(&service, 2, 2))
        .expect_err("ended");
    assert_eq!(refused.error, AdmitError::Ended);
    drop(refused);
    let refused = service
        .replace_pixels(key, opaque(&service, 2, 2))
        .expect_err("ended");
    assert_eq!(refused.error, AdmitError::Ended);
    drop(refused);
    teardown(&service);
}

#[test]
fn is_closed_reads_the_closed_flag_for_both_modes_and_close_is_idempotent() {
    for mode in [Mode::Backend, Mode::Headless] {
        let service = service(mode);
        assert!(!service.is_closed());
        let key = create(&service);
        assert!(!service.is_closed(), "creating a resource does not close");
        service.close();
        assert!(service.is_closed());
        service.close();
        assert!(service.is_closed(), "a second close changes nothing");
        // A clone is the same service.
        assert!(service.clone().is_closed());
        let refused = service
            .replace_pixels(key, opaque(&service, 2, 2))
            .expect_err("ended");
        assert_eq!(refused.error, AdmitError::Ended);
        drop(refused);
        teardown(&service);
    }
}

#[test]
fn a_resource_at_the_last_revision_refuses_the_next_request_and_changes_nothing() {
    let service = service(Mode::Backend);
    let key = create(&service);
    step(&service).expect("revision 1");
    service.force_requested(key, u64::MAX);
    let before = (service.stats(), status(&service, key));
    let refused = service
        .replace_pixels(key, opaque(&service, 2, 2))
        .expect_err("no revision left");
    assert_eq!(refused.error, AdmitError::RevisionsExhausted);
    drop(refused);
    let after = (service.stats(), status(&service, key));
    assert_eq!(after.1, before.1);
    assert_eq!(after.0.registry, before.0.registry);
    assert_eq!(after.0.jobs.reserved, before.0.jobs.reserved);
    teardown(&service);
}
