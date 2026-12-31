//! Snapshot parity, sink checks, refusal priority, and failed-start bridge detach tests.

use super::*;

#[test]
fn a_scripts_quad_arrives_at_the_fake_side_with_its_generation_rectangles_and_filter() {
    let outcome = run_script(
        Script::default(),
        &format!("render.quad{{image='small.png', x=10, y=5}}\n{OPEN_AND_CLOSE}"),
    );
    assert_eq!(outcome.end, RunEnd::Finished);
    assert!(
        outcome
            .log
            .contains(&"presenter start with the side's slot".to_owned()),
        "{:?}",
        outcome.log
    );
    let (generation, requested, placed) = outcome.scenes.first().expect("a scene").clone();
    assert!(generation >= 1 && requested);
    // At (10, 5) points, at the fake window's scale of 2: 8 x 4 image pixels become 16 x 8 device pixels.
    assert_eq!(
        placed,
        Some((
            [20, 10, 36, 18],
            [0.0, 0.0, 8.0, 4.0],
            ck_render_2d::Filter::Nearest.to_string()
        ))
    );
    let counts = outcome.harness.bridge.counts();
    assert_eq!((counts.accepted, counts.discarded), (1, 0), "{counts:?}");
}

#[test]
fn clear_quad_arrives_as_no_quad_with_a_newer_generation() {
    let outcome = run_script(
        Script::default(),
        "render.quad{image='small.png', x=10, y=5}\n\
         window.on_opened(function() render.clear_quad() window.close() end)",
    );
    assert_eq!(outcome.end, RunEnd::Finished);
    let first = outcome.scenes.first().expect("the quad's scene").clone();
    let last = outcome.scenes.last().expect("a last scene").clone();
    assert!(first.2.is_some(), "{:?}", outcome.scenes);
    assert_eq!(last.2, None, "clear_quad is no quad: {:?}", outcome.scenes);
    assert!(!last.1, "and nothing is requested");
    assert!(last.0 > first.0, "with its own generation");
}

/// What a Metal-shaped scene (`Shape`) and a Vulkan-path scene both come to.
fn plain(scene: &Scene) -> Shape {
    (
        scene.0,
        scene.1,
        scene
            .2
            .as_ref()
            .map(|(destination, source, _)| (*destination, *source)),
    )
}

#[test]
fn the_same_script_gives_the_same_snapshots_to_a_metal_shaped_backend_and_to_the_vulkan_path() {
    let (metal, metal_end) = snapshots_of(|harness, seen| {
        Renderer::new(
            Recording {
                inner: crate::fakes::FakeGpu::default(),
                seen,
            },
            Arc::clone(&harness.bridge),
        )
    });
    // The very script `snapshots_of` runs, through the Vulkan path.
    let vulkan = run_script(Script::default(), SCRIPT);
    assert_eq!(metal_end, RunEnd::Finished);
    assert_eq!(vulkan.end, RunEnd::Finished);
    assert!(!metal.is_empty(), "the bridge published to the backend");
    let vulkan_shapes: Vec<Shape> = vulkan.scenes.iter().map(plain).collect();
    assert_eq!(metal, vulkan_shapes, "the same script, the same snapshots");
}

#[test]
fn start_refuses_a_sink_the_side_did_not_make_and_starts_nothing() {
    let (run, log) = run_over(Script::default());
    let (backend, mut adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    let created = backend.create_window(&desc()).expect("a window");
    // A sink of another run's side.
    let (other_run, _other_log) = run_over(Script::default());
    let (_other_backend, mut other_adapter) = parts(&other_run);
    let foreign: Arc<dyn QuadSink> = other_adapter.new_sink();
    let own = adapter.new_sink();
    let refused = Gpu2d::start(&mut adapter, (), &desc(), created.pixel_size, foreign);
    assert_eq!(
        refused.expect_err("a foreign sink"),
        "the sink is not the one this backend made"
    );
    assert!(
        run.state.borrow().presenter.is_none(),
        "nothing was started"
    );
    let log = events(&log);
    assert!(
        !log.iter().any(|event| event.starts_with("presenter start")),
        "{log:?}"
    );
    // The sink it made starts it.
    assert!(Gpu2d::start(&mut adapter, (), &desc(), created.pixel_size, own).is_ok());
}

#[test]
fn a_sink_made_before_a_later_one_is_stale_and_is_refused() {
    let (run, _log) = run_over(Script::default());
    let (backend, mut adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    let created = backend.create_window(&desc()).expect("a window");
    let stale = adapter.new_sink();
    let _current = adapter.new_sink();
    assert!(Gpu2d::start(&mut adapter, (), &desc(), created.pixel_size, stale).is_err());
}

#[test]
fn a_refusal_from_the_fake_side_is_one_failed_taken_before_the_presenters_reports() {
    let outcome = run_script(
        Script {
            refuse_quads: true,
            presenter: PresenterScript {
                fail: Some("scripted presenter failure".to_owned()),
                ..PresenterScript::default()
            },
            ..Script::default()
        },
        "render.quad{image='small.png', x=10, y=5}\nwindow.on_opened(function() end)",
    );
    let RunEnd::Failed(message) = &outcome.end else {
        panic!("the refusal ends the run: {:?}", outcome.end);
    };
    assert!(
        message.contains("the fake side refused a quad"),
        "the side's refusal is first: {message}"
    );
    assert!(
        !message.contains("scripted presenter failure"),
        "and the presenter's failure came after it: {message}"
    );
}

#[test]
fn a_refusal_is_reported_once_by_the_adapter() {
    // The adapter alone: the side's refusal first, once, then the presenter's reports as they are.
    let (run, _log) = run_over(Script {
        presenter: PresenterScript {
            fail: Some("presenter failure".to_owned()),
            ..PresenterScript::default()
        },
        ..Script::default()
    });
    let (backend, mut adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    let created = backend.create_window(&desc()).expect("a window");
    start_on(&mut adapter, &created).expect("started");
    assert_eq!(
        adapter.take_report(),
        Some(PresenterReport::FirstFrameQueued)
    );
    assert_eq!(
        adapter.take_report(),
        Some(PresenterReport::Failed {
            message: "presenter failure".to_owned()
        })
    );
    assert_eq!(adapter.take_report(), None);
}

#[test]
fn a_failed_start_detaches_the_bridge() {
    let (run, _log) = run_over(Script {
        presenter: PresenterScript {
            start_error: Some("no device".to_owned()),
            ..PresenterScript::default()
        },
        ..Script::default()
    });
    let harness = Harness::new(WINDOW, Extras::default());
    let (backend, adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    let created = backend.create_window(&desc()).expect("a window");
    let mut renderer = Renderer::new(adapter, Arc::clone(&harness.bridge));
    let failure = Presenter::start(&mut renderer, (), &desc(), created.pixel_size)
        .expect_err("the presenter does not start");
    assert!(failure.contains("no device"), "{failure}");
    assert_eq!(
        harness.bridge.phase(),
        ck_render_2d::Phase::Ended,
        "a failed start detaches the bridge"
    );
}
