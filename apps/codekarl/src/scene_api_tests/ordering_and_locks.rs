//! Value-error precedence, lock-free quad decode, and first-load upload span tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// review 1: the order of the checks, and the writer lock around the legacy lane's I/O
// ---------------------------------------------------------------------------------------------

/// A well-formed texture token and quad token that name nothing in the rig's registry (foreign): they pass the syntax
/// checks, so only an earlier or later *value* check decides the error.
const TEXTURE_TOKEN: &str = "ck1:tex:0000000000000001:00000001:0000000000000001";
const QUAD_TOKEN: &str = "ck1:quad:0000000000000001:00000001:0000000000000001";

/// Calls whose cheap values are bad, with the text each error must have, whatever the backend or the end of the run.
fn cheap_value_errors() -> Vec<(String, &'static str, &'static str)> {
    let long_name = "x".repeat(1025);
    vec![
        (
            "texture.load('../a.png')".to_owned(),
            "texture.load: ",
            "../a.png",
        ),
        (
            "texture.load('/etc/passwd')".to_owned(),
            "texture.load: ",
            "/etc/passwd",
        ),
        (
            format!("texture.load('{long_name}')"),
            "texture.load: ",
            "1024",
        ),
        (
            format!("render.create_quad{{texture='{TEXTURE_TOKEN}', width=0, height=4}}"),
            "render.create_quad: ",
            "width",
        ),
        (
            format!("render.create_quad{{texture='{TEXTURE_TOKEN}', width=4, height=-1}}"),
            "render.create_quad: ",
            "height",
        ),
        (
            format!("render.create_quad{{texture='{TEXTURE_TOKEN}', x=1/0, width=4, height=4}}"),
            "render.create_quad: ",
            "finite",
        ),
        (
            format!("render.set_position('{QUAD_TOKEN}', 0/0, 1)"),
            "render.set_position: ",
            "finite",
        ),
        (
            format!("render.set_rect('{QUAD_TOKEN}', 1, 2, 3, 0)"),
            "render.set_rect: ",
            "height",
        ),
        (
            format!("render.set_rect('{QUAD_TOKEN}', 1, 2, 3e12, 4)"),
            "render.set_rect: ",
            "width",
        ),
    ]
}

/// The cheap value checks (the name rules and the byte cap, the numbers of a rectangle) come before the no-service refusal
/// and before the end's: in a run without a service, after the run's end and in a live one the same error, never "no
/// resource service" or `Ended`; a call with good values still gets the refusal (the control).
#[test]
fn cheap_value_errors_come_before_the_backend_and_the_end_refusal() {
    let glfw = Rig::new(Kind::NoService);
    let ended = Rig::new(Kind::Native);
    ended.service().close();
    let native = Rig::new(Kind::Native);
    for (call, prefix, needle) in cheap_value_errors() {
        for (label, rig) in [
            ("no service", &glfw),
            ("ended", &ended),
            ("native", &native),
        ] {
            let error = rig.error(&call);
            assert!(error.starts_with(prefix), "{label}: {call}: {error}");
            assert!(error.contains(needle), "{label}: {call}: {error}");
            assert!(
                !error.contains("no resource service") && !error.contains("has ended"),
                "{label}: {call}: {error}"
            );
        }
    }
    // The control: good values get the refusal of the backend or of the end.
    assert!(
        glfw.error("texture.load('a.png')")
            .contains("this run has no resource service")
    );
    assert!(
        glfw.error(&format!(
            "render.create_quad{{texture='{TEXTURE_TOKEN}', width=4, height=4}}"
        ))
        .contains("this run has no resource service")
    );
    assert!(
        ended
            .error(&format!("render.set_position('{QUAD_TOKEN}', 1, 2)"))
            .contains("the resource service has ended")
    );
    assert!(
        ended
            .error("texture.load('a.png')")
            .contains("the resource service has ended")
    );
}

/// Nothing is retained before the geometry is valid: a **released** texture token with a bad rectangle reports the
/// rectangle (a retain first would have reported the stale token), and with a good rectangle the stale token; the
/// registry and the job slots never change.
#[test]
fn create_quad_checks_the_rectangle_before_it_takes_a_reference() {
    let rig = Rig::new(Kind::Native);
    let texture = rig.token("return texture.load('a.png')");
    assert_eq!(rig.error(&format!("texture.release('{texture}')")), "ok");
    let before = rig.service().stats();
    let bad = rig.error(&format!(
        "render.create_quad{{texture='{texture}', width=0, height=4}}"
    ));
    assert!(
        bad.contains("width") && !bad.contains("no longer usable"),
        "{bad}"
    );
    let good = rig.error(&format!(
        "render.create_quad{{texture='{texture}', width=4, height=4}}"
    ));
    assert!(good.contains("no longer usable"), "{good}");
    let after = rig.service().stats();
    assert_eq!(
        after.registry, before.registry,
        "no reference was left behind"
    );
    assert_eq!(after.jobs.reserved, before.jobs.reserved);
}

/// The upgraded `render.quad` reads and decodes the image **without the writer's lock**: the seam right before and right
/// after the lane's admission (the I/O) finds the lock free, by `try_lock` and not by time; the quad is installed all the
/// same. Negative control: a lock held across the admission would fail the seam's assertion.
#[test]
fn the_upgraded_render_quad_holds_no_writer_lock_while_the_lane_reads_and_decodes() {
    let rig = Rig::with(Kind::Native, true, ResourceLimits::DEFAULT);
    let points = Arc::new(Mutex::new(Vec::new()));
    {
        let (end, points) = (rig.end.clone(), Arc::clone(&points));
        rig.end.set_lane_seam(Arc::new(move |point| {
            assert!(
                end.writer_lock_is_free(),
                "the writer's lock was held {point} the lane's admission"
            );
            points
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(point);
        }));
    }
    assert_eq!(
        rig.error("render.quad{image = 'a.png', x = 3, y = 4}"),
        "ok"
    );
    assert_eq!(
        *points.lock().unwrap(),
        ["before_admit", "after_admit"],
        "the seam ran on both sides of the admission"
    );
    // The hook (the completion of a callback) publishes the compatibility quad as before.
    let (_owner, _dir) = rig.vm("function startup() render.quad{image = 'b.png'} end\n");
    assert!(rig.seen.compat().is_some());
    assert_eq!(
        points.lock().unwrap().len(),
        4,
        "the second call passed through the seam too"
    );
    // A failure is the same refusal, with the lock free again.
    let error = rig.error("render.quad{image = 'missing.png'}");
    assert!(error.starts_with("render.quad:"), "{error}");
    assert!(rig.end.writer_lock_is_free());
    // After the writer's end the call says so, without having read the image.
    rig.end.end();
    assert!(
        rig.error("render.quad{image = 'a.png'}")
            .contains("run has ended")
    );
}

/// CK-129 review 2 (F2): the first load is stamped **before** the request is published to the loaders. The service wakes the loaders
/// from inside `service.load`, on the caller's thread, after the request is queued; here that wake holds the caller until the work
/// has been decoded and "adopted" by the stand-ins for the other threads (the test thread, with the hub's own clock). Whatever the
/// caller does after the wake, the stamp must precede the ready time. Negative control: stamping after `service.load` returns (the old
/// order) gives a stamp after the ready time.
#[test]
fn the_first_load_is_stamped_before_other_threads_can_finish_it() {
    use std::sync::atomic::AtomicU64;
    use std::sync::mpsc;
    use std::thread;

    use crate::metrics::MetricsHub;

    let rig = Rig::new(Kind::Headless);
    let tick = Arc::new(AtomicU64::new(1_000));
    let clock: ck_window::UptimeNs = {
        let tick = Arc::clone(&tick);
        Arc::new(move || tick.fetch_add(1, Ordering::SeqCst))
    };
    let hub = Arc::new(MetricsHub::new(clock, false));
    let (enqueued_tx, enqueued_rx) = mpsc::channel::<()>();
    let (resume_tx, resume_rx) = mpsc::channel::<()>();
    let resume_rx = Mutex::new(resume_rx);
    let wake: ck_resources::ServiceWake = Arc::new(move || {
        // The request is queued; the caller stays here until the others have finished the work.
        let _ = enqueued_tx.send(());
        let _ = resume_rx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv();
    });
    let service = ResourceService::with_assets(
        ResourceLimits::DEFAULT,
        Mode::Headless,
        ServiceWakes {
            jobs: Some(wake),
            uploads: None,
            retirements: None,
        },
        Some(Assets::new(rig.root.clone())),
    )
    .expect("a service");
    let extensions = vec![
        rig.extensions[0].clone(),
        texture_api::extension_noting(Some(service.clone()), Some(hub.load_notes())),
    ];
    let caller = thread::spawn(move || run_in_ui(&extensions, "return texture.load('a.png')"));
    enqueued_rx.recv().expect("the load was queued");
    // The loaders decode it and the render thread adopts it before the caller continues.
    while let Some(job) = service.take_job() {
        service.complete(job.run());
    }
    let ready = hub.now();
    resume_tx.send(()).expect("the caller is waiting");
    caller.join().expect("the call returned");
    let first_load = hub.report().first_load_ns;
    assert!(first_load != 0, "the accepted load defined the start");
    assert!(
        first_load < ready,
        "the stamp {first_load} precedes the ready time {ready}, though the work finished before the caller continued"
    );
}

/// CK-129 review 2 (F2): a load the service refuses never defines the span. One registry slot is taken, so the script's load is
/// refused after it was stamped: the start stays unset. Negative control: telling the hub before the outcome is known sets it.
#[test]
fn a_refused_load_never_defines_the_upload_span() {
    use crate::metrics::MetricsHub;

    let limits = ResourceLimits {
        max_textures: 1,
        ..ResourceLimits::DEFAULT
    };
    let rig = Rig::with(Kind::Headless, false, limits);
    rig.service().load("b.png").expect("takes the one slot");
    let hub = Arc::new(MetricsHub::new(Arc::new(|| 5_000), false));
    let extensions = vec![
        rig.extensions[0].clone(),
        texture_api::extension_noting(rig.service.clone(), Some(hub.load_notes())),
    ];
    let error = error_in_ui(&extensions, "texture.load('a.png')");
    assert!(error.contains("texture.load"), "{error}");
    assert_eq!(
        hub.report().first_load_ns,
        0,
        "the refused load defined nothing"
    );
}
