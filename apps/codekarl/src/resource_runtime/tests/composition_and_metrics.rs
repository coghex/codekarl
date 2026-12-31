//! Resource composition, runtime wiring, and Metal metrics record tests.

use super::*;

#[test]
fn composition_uses_the_headless_mode_and_the_backend_mode_for_both_windowed_backends() {
    let relay = ck_render_2d::WakeRelay::default();
    let config = ResourceConfig::default();
    let headless = compose(config, Mode::Headless, &relay, None).expect("headless service");
    assert_eq!(headless.mode(), ck_resources::Mode::Headless);
    assert_eq!(headless.limits(), config.service);
    for backend in [Backend::NativeMetal, Backend::GlfwVulkan] {
        let windowed =
            compose(config, Mode::Windowed(backend), &relay, None).expect("windowed service");
        assert_eq!(windowed.mode(), ck_resources::Mode::Backend, "{backend:?}");
        assert_eq!(windowed.limits(), config.service, "{backend:?}");
    }
}

#[test]
fn native_composition_routes_upload_and_retirement_wakes_through_the_relay() {
    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("checker.png"),
        crate::testing::png(1, 1, &[1, 2, 3, 4]),
    )
    .expect("write checker asset");
    let relay = ck_render_2d::WakeRelay::default();
    let service = compose(
        ResourceConfig::default(),
        Mode::Windowed(Backend::NativeMetal),
        &relay,
        Some(assets.0.clone()),
    )
    .expect("native service");
    let key = service.load("checker.png").expect("admit checker");
    let job = service.take_job().expect("checker load job");
    service.complete(job.run());
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = Arc::clone(&wakes);
    relay.connect(Arc::new(move || {
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    // A backend-mode completion notifies the upload wake. The relay keeps that wake sticky until
    // the presenter exists, then delivers it exactly once.
    assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
    let retained = service.retain(key).expect("retain checker for retirement");
    service.release(key).expect("release checker owner");
    drop(retained);
    assert_eq!(
        wakes.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the configured retirement wake also reaches the relay"
    );
    service.close();
    let _ = service.finish_teardown();
}

#[test]
fn headless_composition_reads_from_the_configured_assets_root() {
    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("loaded.png"),
        crate::testing::png(1, 1, &[5, 6, 7, 255]),
    )
    .expect("write configured asset");
    let service = compose(
        ResourceConfig::default(),
        Mode::Headless,
        &ck_render_2d::WakeRelay::default(),
        Some(assets.0.clone()),
    )
    .expect("compose headless resources");
    let key = service.load("loaded.png").expect("admit configured asset");
    let job = service.take_job().expect("take asset load");
    service.complete(job.run());
    assert_eq!(
        service.status(key).expect("loaded resource").state,
        ck_resources::StatusState::CpuReady
    );
    service.close();
    let _ = service.finish_teardown();
}

#[test]
fn a_loader_result_returning_after_close_is_discarded() {
    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("late.png"),
        crate::testing::png(1, 1, &[5, 6, 7, 255]),
    )
    .expect("write configured asset");
    let service = compose(
        ResourceConfig::default(),
        Mode::Headless,
        &ck_render_2d::WakeRelay::default(),
        Some(assets.0.clone()),
    )
    .expect("compose headless resources");
    let key = service.load("late.png").expect("admit asset");
    let job = service.take_job().expect("take loader job");
    service.close();
    service.complete(job.run());
    assert_eq!(service.stats().jobs.reserved, 0);
    assert_eq!(service.check(key), Err(ck_resources::HandleError::Closed));
    let mut uploads = Vec::new();
    service.take_uploads(&mut uploads, usize::MAX);
    assert!(uploads.is_empty(), "a late result must not become visible");
    let _ = service.finish_teardown();
}

struct ShutdownLoad {
    service: ResourceService,
    seen: Arc<Mutex<bool>>,
    order: Arc<Mutex<Vec<&'static str>>>,
}

impl Owner for ShutdownLoad {
    fn name(&self) -> &'static str {
        "ui"
    }
    fn wait_ready(&mut self, _: Duration) -> Result<(), OwnerError> {
        Ok(())
    }
    fn poll_ready(&mut self, _: Duration) -> Result<Progress, OwnerError> {
        Ok(Progress::Done)
    }
    fn request_start(&mut self) -> Result<(), OwnerError> {
        Ok(())
    }
    fn await_started(&mut self, _: Duration) -> Result<(), OwnerError> {
        Ok(())
    }
    fn poll_started(&mut self, _: Duration) -> Result<Progress, OwnerError> {
        Ok(Progress::Done)
    }
    fn request_stop(&mut self) -> Result<(), OwnerError> {
        self.order.lock().unwrap().push("ui.shutdown");
        *self.seen.lock().unwrap() = match self.service.load("late.png") {
            Err(ck_resources::AdmitError::Ended) => true,
            Ok(key) => {
                self.service
                    .release(key)
                    .expect("release negative-control load");
                false
            }
            Err(error) => panic!("unexpected admission result: {error}"),
        };
        Ok(())
    }
    fn await_stopped(&mut self, _: Duration) -> Result<(), OwnerError> {
        Ok(())
    }
    fn cancel(&mut self) {}
    fn wait_finished(&mut self, _: Duration) -> bool {
        true
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the four teardown orders and their final record share one composition"
)]
fn run_closes_admission_before_vm_shutdown_in_headless_and_native_fake_modes() {
    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("scene.png"),
        crate::testing::png(1, 1, &[1, 2, 3, 4]),
    )
    .expect("write scene texture");
    for mode in [ck_resources::Mode::Headless, ck_resources::Mode::Backend] {
        for with_close in [true, false] {
            let service = ResourceService::with_assets(
                ResourceLimits::DEFAULT,
                mode,
                ck_resources::ServiceWakes::default(),
                Some(ck_resources::Assets::new(&assets.0)),
            )
            .expect("resource service");
            let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
            let key = service.load("scene.png").expect("admit scene texture");
            let job = service.take_job().expect("take scene texture job");
            service.complete(job.run());
            let mut writer = bridge.take_writer().expect("scene writer");
            writer
                .create_quad(
                    service.retain(key).expect("retain scene texture"),
                    0.0,
                    0.0,
                    1.0,
                    1.0,
                )
                .expect("add scene texture");
            service.release(key).expect("release public texture owner");
            assert!(writer.publish(), "publish scene texture");
            let (_, render_end) =
                crate::render_api::extension_with_end(None, writer, None, None, false);
            let notes = Rc::new(RunNotes::default());
            let observed = Arc::new(Mutex::new(false));
            let order = Arc::new(Mutex::new(Vec::new()));
            let owner_service = service.clone();
            let owner_observed = Arc::clone(&observed);
            let owner_order = Arc::clone(&order);
            let runtime_service =
                RuntimeService::new(service.clone(), Duration::from_secs(1), notes, render_end)
                    .with_order(Arc::clone(&order));
            let runtime = Runtime::new(vec![Box::new(runtime_service)])
                .with_owners(vec![OwnerSpawn::new("ui", move || {
                    Ok(Box::new(ShutdownLoad {
                        service: owner_service,
                        seen: owner_observed,
                        order: owner_order,
                    }))
                })])
                .with_run({
                    let service = service.clone();
                    let bridge = Arc::clone(&bridge);
                    let order = Arc::clone(&order);
                    move |_| {
                        bridge.detach();
                        order.lock().unwrap().push("bridge.detach");
                        if mode == ck_resources::Mode::Backend {
                            service.detach_backend();
                            order.lock().unwrap().push("backend.detach");
                        }
                        if with_close {
                            service.close();
                            order.lock().unwrap().push("service.close");
                        }
                        RunEnd::Finished
                    }
                });
            let report = runtime.run_report();
            assert!(
                matches!(report.outcome, Outcome::Clean),
                "{mode:?}: {:?}; registry {:?}",
                report.outcome,
                service.stats().registry
            );
            assert_eq!(
                *observed.lock().unwrap(),
                with_close,
                "the close step refuses shutdown loads; the negative control admits one"
            );
            assert_budgets_zero(&service);
            if with_close {
                let events = order.lock().unwrap().clone();
                let position = |event| events.iter().position(|seen| *seen == event).unwrap();
                assert!(position("bridge.detach") < position("service.close"));
                assert!(position("service.close") < position("ui.shutdown"));
                assert!(position("ui.shutdown") < position("resources.stop"));
                assert!(position("resources.stop") < position("pool.shutdown.start"));
                assert!(position("pool.shutdown.start") < position("pool.shutdown.end"));
                assert!(position("pool.shutdown.end") < position("finish_teardown"));
                assert!(
                    position("finish_teardown") < position("final_record"),
                    "the final record follows the reconciliation: {events:?}"
                );
                assert_eq!(
                    events
                        .iter()
                        .filter(|seen| **seen == "final_record")
                        .count(),
                    1,
                    "written once"
                );
            }
        }
    }
}

#[test]
fn the_final_record_counts_what_is_left_after_the_reconciliation_not_what_the_writer_still_holds() {
    // Negative control: the record taken where the run closure returns (before the VMs finished and the holders were
    // released) shows the writer's quad texture still live; the one after the reconciliation shows none.
    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("scene.png"),
        crate::testing::png(1, 1, &[1, 2, 3, 4]),
    )
    .expect("write scene texture");
    let service = ResourceService::with_assets(
        ResourceLimits::DEFAULT,
        ck_resources::Mode::Backend,
        ck_resources::ServiceWakes::default(),
        Some(ck_resources::Assets::new(assets.0.clone())),
    )
    .expect("resource service");
    let decoded = service
        .create_decoded("scene.png")
        .expect("decoded texture");
    let texture = service.retain(decoded.key).expect("scene texture ref");
    service.release(decoded.key).expect("release public owner");
    let early = final_record(&service.stats(), None, false, &[]);
    assert!(
        early.contains("1 live"),
        "the writer still holds it: {early}"
    );
    drop(texture);
    service.close();
    let _ = service.finish_teardown();
    let late = final_record(&service.stats(), None, false, &[]);
    assert!(
        late.contains("0 live,") && late.contains("0 referenced at finish_teardown"),
        "{late}"
    );
    assert!(late.ends_with("complete"), "{late}");
    assert!(
        final_record(&service.stats(), None, true, &[]).ends_with("incomplete"),
        "an incomplete run says so"
    );
    let gpu = crate::windowed::GpuFigures {
        textures_created: 7,
        bindless_slots: 17,
        upload_texture_bytes_peak: 19,
        upload_staging_bytes_peak: 23,
        checker_texture_bytes: 11,
        checker_staging_bytes: 13,
        instance_buffer_bytes: 17,
        checker_instances_peak: 3,
        frames: 5,
    };
    let with_gpu = final_record(&service.stats(), Some(&gpu), false, &[]);
    for needle in [
        "textures created 7",
        "frames 5",
        "bindless_slots=17",
        "upload texture peak 19 B",
        "upload staging peak 23 B",
        "checker texture 11 B",
        "checker staging 13 B",
        "instance buffer 17 B",
        "checker instances (most in one frame) 3",
    ] {
        assert!(with_gpu.contains(needle), "{needle}: {with_gpu}");
    }
}
