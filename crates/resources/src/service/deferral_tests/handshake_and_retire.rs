//! Return-handshake waking, in-transit refusals, deferral retirement, and epoch tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The handshake
// ---------------------------------------------------------------------------------------------

/// With the front deferred and bytes in transit, queuing CPU jobs and making spurious wakes keeps its reservation
/// attempts at one; later file jobs are not taken while the queue is non-empty, CPU jobs are. Then, with no call by the
/// test thread but the backend dropping its `Arc`, the front is retried and completes. Negative control: without the
/// wake on returned bytes the deferred job never resumes and the bounded wait fails.
#[test]
fn a_deferred_front_is_not_retried_without_a_return_and_resumes_after_one_with_no_call() {
    let mut rig = Rig::new(2, &[3072]);
    let holder = rig.holders[0];
    let file = rig.load("f1.png");
    rig.start();
    wait_until("the job is deferred", || rig.deferred_keys() == vec![file]);
    assert_eq!(rig.script.count(Stage::BeforeAttempt, Some(file)), 1);
    let later = rig.load("f2.png");
    for _ in 0..5 {
        rig.cpu_job_runs();
        rig.service.poke();
    }
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(file)),
        1,
        "no repeated retry without a relevant change"
    );
    assert_eq!(
        rig.script.count(Stage::BeforeAttempt, Some(later)),
        0,
        "later file jobs wait"
    );
    assert_eq!(state(&rig.service, later), StatusState::Pending);
    // The backend drops its Arc; nothing else is called.
    rig.release(holder);
    wait_for_status(&rig.service, file, "the deferred job resumed", |s| {
        s.state == StatusState::Uploading
    });
    // File admission reopened: the later job is tried, and waits for the next return in its turn.
    wait_until("the later job was deferred", || {
        rig.deferred_keys() == vec![later]
    });
    rig.backend().take_all(&rig.service);
    rig.release(file);
    wait_for_status(&rig.service, later, "the later job ran", |s| {
        s.state == StatusState::Uploading
    });
    rig.finish();
}

/// A return **before** the flag is set (between the refused attempt and the flag), **between** setting it and recording
/// the deferral, and **after** recording it: in each the front becomes eligible (immediately or by the notification),
/// never sleeping forever. Negative controls: a deferral recorded with the epoch read at recording time loses the first
/// two; a returner that does not notify loses the third.
#[test]
fn a_return_at_any_point_of_the_handshake_is_not_lost() {
    for stage in [Stage::Refused, Stage::Checked, Stage::FlagRaised] {
        let mut rig = Rig::new(1, &[3072]);
        let holder = rig.holders[0];
        let file = rig.load("f1.png");
        let fake = Arc::clone(&rig.fake);
        rig.script.on(stage, Some(file), move |_| {
            // The first time only: the retry reaches this point again only if it is refused again.
            let _ = fake
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .release(holder);
        });
        rig.start();
        wait_for_status(
            &rig.service,
            file,
            &format!("a return at {stage:?} is not lost"),
            |s| s.state == StatusState::Uploading,
        );
        rig.finish();
    }

    // After recording: the loader that recorded it is held; the other one sleeps; the return is made by the test thread
    // and must wake the sleeper.
    let mut rig = Rig::new(2, &[3072]);
    let holder = rig.holders[0];
    let file = rig.load("f1.png");
    let held = rig.script.hold(Stage::Recorded, Some(file));
    rig.start();
    rig.script.wait_for(Stage::Recorded, Some(file), 1);
    wait_until("the other loader is asleep", || {
        rig.service.waiting_loaders() == 1
    });
    assert_eq!(rig.deferred_keys(), vec![file]);
    rig.release(holder);
    wait_for_status(
        &rig.service,
        file,
        "the sleeper was woken by the return",
        |s| s.state == StatusState::Uploading,
    );
    held.open();
    rig.finish();
}

/// A refusal with nothing in transit (every byte held by a live caller reservation) fails the request with the capacity
/// error at once, in both modes; nothing blocks.
#[test]
fn a_refusal_with_nothing_in_transit_is_a_capacity_error() {
    for mode in [Mode::Backend, Mode::Headless] {
        let scratch = Scratch::new();
        write_png(scratch.path(), "f1.png", WIDTH, FILE_HEIGHT, [1, 2, 3, 255]);
        let service = file_service(scratch.path(), mode, limits(1, MIB64));
        // 48 MiB held by a caller's reservation: not finished pixels, so nothing is in transit.
        let held = service.reserve_pixels(WIDTH, 3072).expect("reserved");
        let key = service.load("f1.png").expect("admitted");
        assert_eq!(
            step(&service),
            Some((key, 1)),
            "the job returns: it does not wait"
        );
        let now = status(&service, key);
        assert_eq!(now.state, StatusState::Failed);
        let message = now.error.expect("an error").message().to_owned();
        assert!(
            message.contains("not enough CPU pixel bytes")
                && message.contains(&format!("{} needed", 32 * MIB)),
            "{message}"
        );
        assert!(service.deferred().is_empty());
        drop(held);
        teardown(&service);
    }
}

/// A refusal while finished pixels are in transit is not a failure: the job is deferred (`pending`, no image-sized
/// allocation held) and, once the fake backend drops its `Arc`, it is handed out again as the retry and completes.
#[test]
fn a_refusal_while_pixels_are_in_transit_waits_and_is_retried_once_they_return() {
    let scratch = Scratch::new();
    write_png(scratch.path(), "f1.png", WIDTH, FILE_HEIGHT, [1, 2, 3, 255]);
    let service = file_service(scratch.path(), Mode::Backend, limits(1, MIB64));
    let reservation = service.reserve_pixels(WIDTH, 3072).expect("reserved");
    let bytes = vec![0; reservation.byte_len()];
    let cpu = service
        .create_from_pixels(CpuPixels::premultiplied(reservation, bytes).expect("length"))
        .expect("admitted");
    step(&service).expect("the holder's job");
    let mut fake = Backend::default();
    fake.take_all(&service);

    let key = service.load("f1.png").expect("admitted");
    let first = service.take_job().expect("the file job");
    let output = first.run();
    assert!(output.is_deferred());
    service.complete(output);
    assert_eq!(state(&service, key), StatusState::Pending);
    assert_eq!(
        service.stats().cpu_pixels.reserved,
        48 * MIB,
        "nothing image-sized is held"
    );
    assert_eq!(service.deferred().len(), 1);
    assert!(service.take_job().is_none(), "no return yet: no retry");
    assert!(fake.release(cpu) == 1);
    let retry = service.take_job().expect("the retry, after the return");
    assert_eq!(
        state(&service, key),
        StatusState::Decoding,
        "a retry counts as executing"
    );
    service.complete(retry.run());
    assert_eq!(state(&service, key), StatusState::Uploading);
    assert_eq!(status(&service, key).error, None);
    fake.take_all(&service);
    fake.release_all();
    teardown(&service);
}

// ---------------------------------------------------------------------------------------------
// Deferral and retirement (r2)
// ---------------------------------------------------------------------------------------------

/// The deferral is an acceptance decision. (a) The resource's last reference is dropped before the decision and
/// `maintain` has not run: the job is discarded, its job slot returns, the retirement finishes once `maintain` runs.
/// (b) The last reference is dropped after the job joined the deferred queue: `maintain` drops the deferred job and the
/// retirement finishes. In neither case is the job taken again. Negative control: re-queuing without the lifecycle
/// check leaves (a) with a queued job of a retiring entry.
#[test]
fn a_deferral_is_discarded_or_dropped_when_the_resource_retires() {
    for before_the_decision in [true, false] {
        let scratch = Scratch::new();
        write_png(scratch.path(), "f1.png", WIDTH, FILE_HEIGHT, [1, 2, 3, 255]);
        let service = file_service(scratch.path(), Mode::Backend, limits(1, MIB64));
        let reservation = service.reserve_pixels(WIDTH, 3072).expect("reserved");
        let bytes = vec![0; reservation.byte_len()];
        let holder = service
            .create_from_pixels(CpuPixels::premultiplied(reservation, bytes).expect("length"))
            .expect("admitted");
        step(&service).expect("the holder's job");
        let mut fake = Backend::default();
        fake.take_all(&service);

        let key = service.load("f1.png").expect("admitted");
        let reference = service.retain(key).expect("a reference");
        service.release(key).expect("public ownership ends");
        let job = service.take_job().expect("the file job");
        let output = job.run();
        assert!(output.is_deferred());
        if before_the_decision {
            drop(reference);
            service.complete(output);
            assert!(
                service.deferred().is_empty(),
                "(a) the job was discarded, not kept"
            );
            assert_eq!(
                service.stats().jobs.reserved,
                0,
                "(a) its job slot returned"
            );
            assert!(service.queued_keys().0.is_empty());
        } else {
            service.complete(output);
            assert_eq!(service.deferred().len(), 1, "(b) kept");
            drop(reference);
        }
        // Cleaned up by `maintain`, which finishes the retirement.
        fake.release(holder);
        let started = service.stats().registry.retiring;
        assert_eq!(started, 1);
        let mut keys = Vec::new();
        for _ in 0..4 {
            let _ = service.maintain(8);
            service.take_retirements(&mut keys, 8);
            for retired in keys.drain(..) {
                service.retired(retired);
            }
        }
        assert!(service.deferred().is_empty());
        assert!(service.take_job().is_none(), "the job is not taken again");
        assert_eq!(
            service.stats().registry.retiring,
            0,
            "the retirement finished"
        );
        fake.release_all();
        teardown(&service);
    }
}

/// Once the bytes of every revision were returned and dropped, nothing is in transit: a refusal is a capacity error at
/// once, not a wait for bytes that will never come. (Negative control: in-transit bytes never counted down.)
#[test]
fn a_refusal_after_every_revision_was_dropped_is_a_capacity_error_not_a_wait() {
    let scratch = Scratch::new();
    write_png(scratch.path(), "f1.png", WIDTH, FILE_HEIGHT, [1, 2, 3, 255]);
    let service = file_service(scratch.path(), Mode::Backend, limits(1, MIB64));
    let reservation = service.reserve_pixels(2, 2).expect("reserved");
    let bytes = vec![0; reservation.byte_len()];
    let tiny = service
        .create_from_pixels(CpuPixels::premultiplied(reservation, bytes).expect("length"))
        .expect("admitted");
    step(&service).expect("the tiny job");
    let mut fake = Backend::default();
    fake.take_all(&service);
    fake.release(tiny);
    let held = service
        .reserve_pixels(WIDTH, 3072)
        .expect("a live caller reservation");
    let key = service.load("f1.png").expect("admitted");
    assert_eq!(step(&service), Some((key, 1)));
    let now = status(&service, key);
    assert_eq!(now.state, StatusState::Failed, "{now:?}");
    assert!(
        now.error
            .expect("an error")
            .message()
            .contains("not enough CPU pixel bytes")
    );
    assert!(service.deferred().is_empty());
    drop(held);
    teardown(&service);
}

/// A retry's reservation succeeding decides its outcome: file admission may reopen and the next deferred job is eligible
/// **at once** for one attempt, even though no bytes have returned since its own refused attempt (its epoch is the
/// current one). Tested on the state, because a schedule that needs it requires a deferral recorded after the last
/// return and before the previous retry's reservation, which the real protocol only produces in narrow races.
#[test]
fn after_a_retry_reserves_the_next_front_is_eligible_at_once_whatever_its_epoch() {
    let scratch = Scratch::new();
    let service = file_service(scratch.path(), Mode::Backend, limits(1, MIB64));
    let epoch = service.capacity_epoch();
    let key = |n: u64| TextureKey::new(service.registry().id(), u32::try_from(n).expect("slot"), 1);
    service.plant_deferral(key(2), 1, 2, epoch);
    service.plant_deferral(key(3), 1, 3, epoch);
    assert!(!service.front_eligible_now(), "same epoch: not eligible");
    service.plant_retry(key(1), 1);
    service.retry_reserved(key(1), 1);
    assert!(
        service.front_eligible_now(),
        "eligible at once after the retry's reservation"
    );
    // A reservation reported for a job that is not the retry changes nothing.
    service.plant_retry(key(9), 1);
    service.retry_reserved(key(9), 2);
    assert!(
        service.retry_state().0,
        "the mark of another revision stands"
    );
}

/// A refusal in the gap between a revision's return of bytes and the decrement of its in-transit count: the bytes are
/// back (the epoch advanced before the loader reads it) but still counted in transit, so the refusal looks deferrable and
/// is recorded with an epoch that no return will ever change. The decrement is itself a capacity change, so the front
/// becomes eligible and the retry settles it: nothing is in transit, and the rest of the budget belongs to a live caller
/// reservation, so it is the capacity error. (Negative control: a decrement that advances no epoch strands the job.)
#[test]
fn a_refusal_between_the_return_and_the_last_transit_decrement_is_settled_by_the_decrement() {
    let scratch = Scratch::new();
    write_png(scratch.path(), "f1.png", WIDTH, FILE_HEIGHT, [1, 2, 3, 255]);
    let service = file_service(scratch.path(), Mode::Backend, limits(1, MIB64));
    // 16 MiB held by a backend revision (in transit), 48 MiB by a live caller reservation.
    let reservation = service.reserve_pixels(WIDTH, 1024).expect("reserved");
    let bytes = vec![0; reservation.byte_len()];
    let holder = service
        .create_from_pixels(CpuPixels::premultiplied(reservation, bytes).expect("length"))
        .expect("admitted");
    step(&service).expect("the holder's job");
    let mut fake = Backend::default();
    fake.take_all(&service);
    let live = service
        .reserve_pixels(WIDTH, 3072)
        .expect("a live caller reservation");
    // The last revision's drop is paused after its bytes were returned, before its in-transit count goes down.
    let (reached, release) = (Latch::default(), Latch::default());
    {
        let (reached, release) = (reached.clone(), release.clone());
        service.set_transit_hook(Some(Arc::new(move || {
            reached.open();
            release.wait();
        })));
    }
    let dropper = thread::spawn(move || {
        fake.release(holder);
        fake
    });
    reached.wait();
    let key = service.load("f1.png").expect("admitted");
    let output = service.take_job().expect("the file job").run();
    assert!(
        output.is_deferred(),
        "the refusal looks deferrable: 16 MiB are still counted in transit"
    );
    service.complete(output);
    assert_eq!(service.deferred().len(), 1);
    assert!(service.take_job().is_none(), "nothing has changed yet");
    release.open();
    let mut fake = dropper.join().expect("the drop finished");
    let retry = service
        .take_job()
        .expect("the decrement itself made the front eligible");
    service.complete(retry.run());
    let now = status(&service, key);
    assert_eq!(now.state, StatusState::Failed, "{now:?}");
    assert!(
        now.error
            .expect("an error")
            .message()
            .contains("not enough CPU pixel bytes"),
        "the capacity error, without another return or a wake"
    );
    assert!(service.deferred().is_empty());
    drop(live);
    fake.release_all();
    teardown(&service);
}
