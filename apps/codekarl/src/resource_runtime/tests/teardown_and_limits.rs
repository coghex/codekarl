//! Vulkan final record, teardown draining, and budget/limit enforcement tests.

use super::*;

/// The Vulkan presenter's record writes its own figures and omits the Metal-only ones (never as 0); the part before `gpu:` is
/// byte-identical to the Metal record's for equal service stats. Negative control: the Metal record does carry the omitted
/// figures, so the omission is the Vulkan record's.
#[test]
fn the_vulkan_final_record_writes_its_figures_omits_the_metal_only_ones_and_shares_the_common_part()
{
    let service = ResourceService::with_assets(
        ResourceLimits::DEFAULT,
        ck_resources::Mode::Backend,
        ck_resources::ServiceWakes::default(),
        None,
    )
    .expect("a service");
    service.close();
    let _ = service.finish_teardown();
    let stats = service.stats();
    let vulkan = crate::windowed::VulkanFigures {
        textures_created: 3,
        texture_bytes_peak: 64,
        staging_bytes_peak: 32,
        checker_bytes: 16384,
        frames: 9,
        bindless_slots: 17,
    };
    let metal = crate::windowed::GpuFigures {
        textures_created: 3,
        bindless_slots: 17,
        upload_texture_bytes_peak: 64,
        upload_staging_bytes_peak: 32,
        checker_texture_bytes: 16384,
        checker_staging_bytes: 13,
        instance_buffer_bytes: 17,
        checker_instances_peak: 3,
        frames: 9,
    };
    let on_vulkan = final_record_vulkan(&stats, Some(&vulkan), false, &[]);
    let on_metal = final_record(&stats, Some(&metal), false, &[]);
    let (vulkan_common, vulkan_gpu) = on_vulkan.split_once("; gpu: ").expect("a gpu part");
    let (metal_common, metal_gpu) = on_metal.split_once("; gpu: ").expect("a gpu part");
    assert_eq!(vulkan_common, metal_common, "the common part is identical");
    for needle in [
        "textures created 3",
        "frames 9",
        "bindless_slots=17",
        "upload texture peak 64 B",
        "upload staging peak 32 B",
        "checker texture 16384 B",
    ] {
        assert!(vulkan_gpu.contains(needle), "{needle}: {vulkan_gpu}");
    }
    for omitted in ["checker staging", "instance buffer", "checker instances"] {
        assert!(
            !vulkan_gpu.contains(omitted),
            "{omitted} is Metal-only: {vulkan_gpu}"
        );
        assert!(
            metal_gpu.contains(omitted),
            "control, {omitted}: {metal_gpu}"
        );
    }
    assert!(vulkan_gpu.ends_with("complete"), "{vulkan_gpu}");
    assert!(
        final_record_vulkan(&stats, None, false, &[]).contains("gpu: no presenter"),
        "a run with no presenter says so"
    );
}

#[test]
fn the_final_record_names_the_references_finish_teardown_found_and_the_unfinished_loaders() {
    // A holder that outlives the reconciliation is reported as referenced (the record never claims zero it did not
    // see), and an unfinished loader is named.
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
    let held = service.retain(decoded.key).expect("scene texture ref");
    service.release(decoded.key).expect("release public owner");
    service.close();
    let _ = service.finish_teardown();
    let record = final_record(
        &service.stats(),
        None,
        true,
        &["resource loader 1".to_owned()],
    );
    assert!(
        record.contains(" 1 referenced at finish_teardown"),
        "{record}"
    );
    assert!(record.contains("incomplete"), "{record}");
    assert!(
        record.ends_with("; unfinished loaders: resource loader 1"),
        "{record}"
    );
    drop(held);
}

#[test]
fn a_pool_that_cannot_start_reconciles_writes_the_final_record_once_and_names_the_unfinished_loaders()
 {
    let service = ResourceService::with_assets(
        ResourceLimits::DEFAULT,
        ck_resources::Mode::Backend,
        ck_resources::ServiceWakes::default(),
        None,
    )
    .expect("resource service");
    let order = Arc::new(Mutex::new(Vec::new()));
    let notes = Rc::new(RunNotes::default());
    let runtime_service = RuntimeService::new(
        service.clone(),
        Duration::from_secs(1),
        Rc::clone(&notes),
        empty_render_end(),
    )
    .with_order(Arc::clone(&order));
    let error = runtime_service.start_failed(&ck_resources::SpawnError {
        index: 1,
        source: std::io::Error::other("no threads"),
        unfinished: vec!["resource loader 0".to_owned()],
    });
    let text = error.to_string();
    assert!(text.contains("cannot start loader thread 1"), "{text}");
    assert!(
        text.contains("unfinished loader threads: resource loader 0"),
        "{text}"
    );
    assert!(service.is_closed(), "admission is closed");
    assert!(notes.resources_incomplete.get());
    assert_eq!(
        *order.lock().unwrap(),
        ["finish_teardown", "final_record"],
        "reconciled, then the one final record"
    );
}

#[test]
fn failed_start_releases_the_parent_scene_holder_before_resource_finish() {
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
    let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut writer = bridge.take_writer().expect("scene writer");
    writer
        .create_quad(texture, 0.0, 0.0, 1.0, 1.0)
        .expect("editable scene quad");
    assert!(writer.publish(), "publish the scene frame");
    bridge.detach();
    let (_, render_end) = crate::render_api::extension_with_end(None, writer, None, None, false);
    let order = Arc::new(Mutex::new(Vec::new()));
    let runtime = Runtime::new(vec![Box::new(
        RuntimeService::new(
            service.clone(),
            Duration::from_secs(1),
            Rc::new(RunNotes::default()),
            render_end,
        )
        .with_order(Arc::clone(&order)),
    )])
    .with_owners(vec![OwnerSpawn::new("ui", || {
        Err("synthetic spawn failure".into())
    })]);
    let report = runtime.run_report();
    assert!(matches!(report.outcome, Outcome::StartFailed { .. }));
    assert_eq!(service.stats().loaders.referenced_at_teardown, 0);
    // An early failure still gets the final record, once, after the reconciliation.
    let events = order.lock().unwrap().clone();
    let position = |event| events.iter().position(|seen| *seen == event);
    assert_eq!(
        events
            .iter()
            .filter(|seen| **seen == "final_record")
            .count(),
        1,
        "{events:?}"
    );
    assert!(
        position("finish_teardown") < position("final_record"),
        "{events:?}"
    );
}

#[test]
fn without_explicit_end_the_parent_scene_holder_survives_resource_finish() {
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
    let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
    let mut writer = bridge.take_writer().expect("scene writer");
    writer
        .create_quad(texture, 0.0, 0.0, 1.0, 1.0)
        .expect("editable scene quad");
    assert!(writer.publish(), "publish the scene frame");
    bridge.detach();
    let (_, render_end) = crate::render_api::extension_with_end(None, writer, None, None, false);
    service.close();
    let _ = service.finish_teardown();
    assert_eq!(service.stats().loaders.referenced_at_teardown, 1);
    drop(render_end);
}

#[test]
fn referenced_resource_at_finish_is_named_and_marks_the_run_incomplete() {
    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("held.png"),
        crate::testing::png(1, 1, &[1, 2, 3, 4]),
    )
    .expect("write held texture");
    let service = ResourceService::with_assets(
        ResourceLimits::DEFAULT,
        ck_resources::Mode::Backend,
        ck_resources::ServiceWakes::default(),
        Some(ck_resources::Assets::new(assets.0.clone())),
    )
    .expect("resource service");
    let decoded = service.create_decoded("held.png").expect("decoded texture");
    let held = service.retain(decoded.key).expect("held texture ref");
    service.release(decoded.key).expect("release public owner");

    let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
    let (_, render_end) = crate::render_api::extension_with_end(
        None,
        bridge.take_writer().expect("scene writer"),
        None,
        None,
        false,
    );
    let notes = Rc::new(RunNotes::default());
    crate::vm::note_unfinished_holder("ui", false, Some(&notes));
    let runtime_service = RuntimeService::new(
        service.clone(),
        Duration::from_secs(1),
        Rc::clone(&notes),
        render_end,
    );
    service.close();
    let error = runtime_service
        .finish_after_shutdown(&ck_resources::LoaderShutdown {
            finished: vec![],
            unfinished: vec![],
            loop_failures: vec![],
            closed_in: Duration::ZERO,
            waited: Duration::ZERO,
        })
        .expect("held reference is reported");
    assert!(error.contains("1 resource entries"), "{error}");
    assert!(error.contains("UI VM"), "{error}");
    assert_eq!(service.stats().loaders.referenced_at_teardown, 1);
    assert!(notes.resources_incomplete.get());

    let report = Report {
        outcome: Outcome::StopFailed {
            failures: vec![Failure {
                service: "resources".into(),
                error: ServiceError::new(error),
            }],
        },
        missed: Vec::new(),
        unfinished: Vec::new(),
        quit: false,
    };
    let status = crate::vm::status_of(&report, notes.resources_incomplete.get(), false);
    assert_eq!(status.code, 1, "the stop itself remains a service failure");
    assert!(status.owners_incomplete);
    assert_eq!(
        crate::lifecycle::decide(&ck_log::FlushOutcome::Complete, status),
        crate::lifecycle::Exit::Immediately,
        "the executable maps the incomplete owner/resource state to exit 3"
    );
    drop(held);
}

#[test]
fn loader_deadline_is_incomplete_but_a_finished_loop_failure_is_ordinary() {
    let mk_service = || {
        ResourceService::with_assets(
            ResourceLimits::DEFAULT,
            ck_resources::Mode::Backend,
            ck_resources::ServiceWakes::default(),
            None,
        )
        .expect("resource service")
    };
    let report = |error: String| Report {
        outcome: Outcome::StopFailed {
            failures: vec![Failure {
                service: "resources".into(),
                error: ServiceError::new(error),
            }],
        },
        missed: Vec::new(),
        unfinished: Vec::new(),
        quit: false,
    };

    let notes = Rc::new(RunNotes::default());
    let stalled = RuntimeService::new(
        mk_service(),
        Duration::ZERO,
        Rc::clone(&notes),
        empty_render_end(),
    );
    let error = stalled
        .finish_after_shutdown(&ck_resources::LoaderShutdown {
            finished: vec![],
            unfinished: vec!["ck-loader-0".into()],
            loop_failures: vec![],
            closed_in: Duration::ZERO,
            waited: Duration::ZERO,
        })
        .expect("deadline failure");
    let incomplete = crate::vm::status_of(&report(error), notes.resources_incomplete.get(), false);
    assert_eq!(
        crate::lifecycle::decide(&ck_log::FlushOutcome::Complete, incomplete),
        crate::lifecycle::Exit::Immediately,
        "a loader past the deadline selects exit 3"
    );

    let notes = Rc::new(RunNotes::default());
    let failed_loop = RuntimeService::new(
        mk_service(),
        Duration::ZERO,
        Rc::clone(&notes),
        empty_render_end(),
    );
    let error = failed_loop
        .finish_after_shutdown(&ck_resources::LoaderShutdown {
            finished: vec!["ck-loader-0".into()],
            unfinished: vec![],
            loop_failures: vec![ck_resources::LoopFailure {
                thread: "ck-loader-0".into(),
                message: "injected loop failure".into(),
            }],
            closed_in: Duration::ZERO,
            waited: Duration::ZERO,
        })
        .expect("loop failure");
    let ordinary = crate::vm::status_of(&report(error), false, false);
    assert_eq!(
        crate::lifecycle::decide(&ck_log::FlushOutcome::Complete, ordinary),
        crate::lifecycle::Exit::Return(1),
        "a loader loop failure after the thread finished selects exit 1"
    );
}
