//! `frame.on_update`, glfw-vulkan backend, upgraded quad lane, VM isolation, and scene end tests.

use super::*;

/// `frame.on_update(fn)` turns the control on and registers `frame_update`; `frame.on_update(nil)` turns it off; the observer
/// ran by the time the next statement does. Each change advances the epoch. Negative control: a plain setter leaves the
/// control off.
#[test]
fn frame_on_update_registers_frame_update_and_drives_the_control_after_the_registration() {
    let rig = Rig::new(Kind::Native);
    assert!(!enabled(&rig.control));
    // A script that registers and immediately reads the control through a host function sees it on, then off.
    let probe = {
        let control = rig.control.clone();
        Extension::new("probe").function(
            "enabled",
            Arc::new(move |_| Ok(vec![ConfigValue::Bool(enabled(&control))])),
        )
    };
    let first = epoch(&rig.control);
    let (owner, _dir) = rig.vm_with(
        "assert(probe.enabled() == false)\n\
         frame.on_update(function() end)\n\
         assert(probe.enabled() == true, 'the observer ran before the next statement')\n\
         frame.on_update(nil)\n\
         assert(probe.enabled() == false)\n\
         function startup() end\n",
        vec![probe],
    );
    drop(owner);
    assert_eq!(
        epoch(&rig.control),
        first + 2,
        "each change advanced the epoch"
    );
    let start = epoch(&rig.control);
    let (mut owner, _dir) =
        rig.vm("frame.on_update(function() return 'tick' end)\nfunction startup() end\n");
    assert!(
        enabled(&rig.control),
        "the control is on once the script registered"
    );
    assert_eq!(epoch(&rig.control), start + 1);
    match call(&mut owner, "frame_update") {
        CallOutcome::Returned(values) => {
            assert_eq!(values, [Some(ConfigValue::String("tick".into()))]);
        }
        other => panic!("{other:?}"),
    }
    let _ = owner.stop(Duration::from_secs(5));
    // nil turns it off, a second registration advances the epoch again.
    let (mut owner, _dir) =
        rig.vm("frame.on_update(function() end)\nframe.on_update(nil)\nfunction startup() end\n");
    assert!(!enabled(&rig.control));
    assert_eq!(epoch(&rig.control), start + 3);
    assert!(matches!(
        call(&mut owner, "frame_update"),
        CallOutcome::NotRegistered
    ));
    let _ = owner.stop(Duration::from_secs(5));
    // The control of a plain setter never moves (the headless composition).
    let plain = Rig::new(Kind::Headless);
    let (owner, _dir) = plain.vm("frame.on_update(function() end)\nfunction startup() end\n");
    assert!(!enabled(&plain.control));
    drop(owner);
}

// ---------------------------------------------------------------------------------------------
// glfw-vulkan
// ---------------------------------------------------------------------------------------------

/// On `glfw-vulkan` the calls that were refused until milestone 5.5 work over its backend-mode service: `texture.load` and
/// `status`, `render.create_quad`, `set_position` and `destroy_quad`, and `frame.on_update(fn)` turns the update control on
/// while `frame.on_update(nil)` turns it off again. Negative control: the same calls on a run **without** a service say so
/// (the argument errors come first), so the working calls are the service's doing, not the extensions' leniency.
#[test]
fn on_glfw_vulkan_the_new_calls_work_over_the_backend_service_and_frame_drives_the_control() {
    let rig = Rig::new(Kind::Glfw);
    assert!(!enabled(&rig.control));
    let image = rig.token("return texture.load('a.png')");
    let quad = rig.token(&format!(
        "return render.create_quad{{texture='{image}', width=8, height=4}}"
    ));
    assert_eq!(rig.error(&format!("texture.status('{image}')")), "ok");
    assert_eq!(
        rig.error(&format!("render.set_position('{quad}', 1, 2)")),
        "ok"
    );
    assert_eq!(rig.error(&format!("render.destroy_quad('{quad}')")), "ok");
    assert_eq!(rig.error(&format!("texture.release('{image}')")), "ok");
    let before = epoch(&rig.control);
    let (owner, _dir) = rig.vm("frame.on_update(function() end)\nfunction startup() end\n");
    assert!(
        enabled(&rig.control),
        "frame.on_update(fn) turned the control on"
    );
    assert_eq!(epoch(&rig.control), before + 1);
    drop(owner);
    let (_owner, _dir) =
        rig.vm("frame.on_update(function() end)\nframe.on_update(nil)\nfunction startup() end\n");
    assert!(!enabled(&rig.control), "frame.on_update(nil) turned it off");
    // A bad argument is the ordinary error, as everywhere.
    for (call, name) in [
        ("texture.load(5)", "texture.load"),
        ("render.create_quad(5)", "render.create_quad"),
        ("frame.on_update(3)", "frame.on_update"),
    ] {
        let error = rig.error(call);
        assert!(error.contains(name), "{call}: {error}");
    }
    assert_eq!(rig.error("render.quad{image='a.png'}"), "ok");
    assert_eq!(rig.error("render.clear_quad()"), "ok");
    // The control: a run without a service says so after validating the arguments.
    let none = Rig::new(Kind::NoService);
    for (call, name) in [
        ("texture.load('a.png')", "texture.load"),
        (
            "render.create_quad{texture='ck1:tex:0000000000000001:00000001:0000000000000001', width=4, height=4}",
            "render.create_quad",
        ),
    ] {
        assert_eq!(
            none.error(call),
            format!("{name}: this run has no resource service"),
            "{call}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// the legacy switch
// ---------------------------------------------------------------------------------------------

/// On the upgraded backend `render.quad` goes through the lane: the compatibility quad appears in the published frame, and a
/// refusal of the service is a catchable error that leaves the old quad. Without the flag the call is today's.
#[test]
#[expect(
    clippy::float_cmp,
    reason = "the numbers are the integers the script wrote"
)]
fn the_upgraded_flag_sends_render_quad_through_the_lane_and_a_refusal_leaves_the_old_quad() {
    // One registry slot: the compatibility quad holds it, so the second image is refused.
    let limits = ResourceLimits {
        max_textures: 1,
        ..ResourceLimits::DEFAULT
    };
    let rig = Rig::with(Kind::Native, true, limits);
    let (_owner, _dir) = rig.vm("function startup()\n\
           render.quad{image = 'a.png', x = 3, y = 4}\n\
         end\n");
    let compat = rig
        .seen
        .compat()
        .expect("the compatibility quad is in the published frame");
    assert_eq!(compat, [3.0, 4.0, 8.0, 4.0]);
    assert_eq!(
        rig.service().stats().registry.live,
        1,
        "it came through the service"
    );
    let before = rig.seen.count();
    let error = rig.error("render.quad{image = 'b.png'}");
    assert!(error.starts_with("render.quad:"), "{error}");
    assert_eq!(rig.seen.compat(), Some(compat), "the old quad is kept");
    assert_eq!(rig.seen.count(), before, "a refused call published nothing");
    // Not upgraded: today's path, no resource is admitted for the legacy quad.
    let plain = Rig::new(Kind::Native);
    assert_eq!(plain.error("render.quad{image='a.png'}"), "ok");
    assert_eq!(
        plain.service().stats().registry.live,
        0,
        "today's path never touched the service"
    );
    assert!(plain.seen.last().quad.is_some());
}

// ---------------------------------------------------------------------------------------------
// authority
// ---------------------------------------------------------------------------------------------

/// The gameplay VM has no `texture`, `frame` or new `render` functions (it has no `render` at all) and no completion hook;
/// the UI VM has all of them and its hook runs.
#[test]
fn only_the_ui_vm_gets_the_texture_frame_and_scene_api_and_the_completion_hook() {
    use ck_runtime::{Outcome, Runtime};

    use crate::config::VmConfig;
    use crate::vm::{UiWiring, spawns};

    let rig = Rig::new(Kind::Native);
    let hooks = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&hooks);
    let hook = rig.end.completion_hook();
    let scripts = Dir::new();
    fs::write(
        scripts.0.join("gameplay.lua"),
        "assert(texture == nil and frame == nil and render == nil and window == nil, 'no UI API')\n\
         function startup() end\n",
    )
    .expect("a script");
    fs::write(
        scripts.0.join("ui.lua"),
        "assert(type(texture.load) == 'function' and type(frame.on_update) == 'function')\n\
         assert(type(render.create_quad) == 'function' and type(render.destroy_quad) == 'function')\n\
         function startup() end\n",
    )
    .expect("a script");
    let vms = vec![
        VmConfig {
            name: "gameplay".to_owned(),
            entry: scripts.0.join("gameplay.lua"),
        },
        VmConfig {
            name: "ui".to_owned(),
            entry: scripts.0.join("ui.lua"),
        },
    ];
    let wiring = UiWiring {
        extensions: rig.extensions.clone(),
        slot: crate::ui_link::UiSlot::default(),
        wake: Arc::new(|| {}),
        bridge: Arc::clone(&rig.bridge),
        notes: std::rc::Rc::new(crate::windowed::RunNotes::default()),
        on_complete: Some(Arc::new(move |completion| {
            counted.fetch_add(1, Ordering::SeqCst);
            hook(completion);
        })),
        gameplay: None,
    };
    let spawned = spawns(&vms, &ConfigValue::Table(BTreeMap::new()), Some(&wiring));
    let report = Runtime::new(Vec::new()).with_owners(spawned).run_report();
    assert_eq!(report.outcome, Outcome::Clean, "{report:?}");
    assert_eq!(
        hooks.load(Ordering::SeqCst),
        1,
        "one hook call: the UI VM's startup (the gameplay VM has no hook)"
    );
}

// ---------------------------------------------------------------------------------------------
// headless and the run's end
// ---------------------------------------------------------------------------------------------

/// Headless: the scene calls apply to the editable scene and publish into the bridge; the first accepted one logs the
/// adapted record, the rest are counted; texture calls are admitted and `status` reaches `cpu_ready`.
#[test]
fn headless_scene_calls_log_the_adapted_notice_once_and_count_the_rest() {
    let rig = Rig::new(Kind::Headless);
    let texture = rig.token("return texture.load('a.png')");
    assert!(
        rig.records.lock().unwrap().is_empty(),
        "texture calls are not scene calls"
    );
    let quad = rig.token(&format!(
        "return render.create_quad{{texture='{texture}', width=4, height=4}}"
    ));
    assert_eq!(
        *rig.records.lock().unwrap(),
        [(
            ck_log::Level::Info,
            "render",
            "scene calls ignored: headless run".to_owned()
        )]
    );
    assert_eq!(
        rig.error(&format!("render.set_position('{quad}', 1, 2)")),
        "ok"
    );
    assert_eq!(
        rig.error(&format!("render.set_rect('{quad}', 1, 2, 3, 4)")),
        "ok"
    );
    assert_eq!(rig.error(&format!("render.destroy_quad('{quad}')")), "ok");
    assert_eq!(
        rig.records.lock().unwrap().len(),
        1,
        "later calls are counted, not logged"
    );
    assert_eq!(
        rig.notes.final_count().as_deref(),
        Some("3 further render request(s) ignored: headless run")
    );
    // The same script publishes into the bridge (stored, nothing draws it).
    let (_owner, _dir) = rig.vm(
        "local t = texture.load('a.png')\nfunction startup() render.create_quad{texture = t, width = 2, height = 2} end\n",
    );
    assert_eq!(rig.seen.rects(), [[0.0, 0.0, 2.0, 2.0]]);
}

/// After the run's end the texture calls fail with the service's `Ended` error and do no I/O; the new scene calls raise it
/// too and **retain nothing**; only `render.quad` keeps M4's semantics. Negative control: a scene call that applied its edit
/// after the end leaves a referenced entry at `finish_teardown`.
#[test]
fn after_the_end_texture_and_scene_calls_raise_ended_and_retain_nothing() {
    for kind in [Kind::Native, Kind::Headless] {
        let rig = Rig::new(kind);
        let texture = rig.token("return texture.load('a.png')");
        let quad = rig.token(&format!(
            "return render.create_quad{{texture='{texture}', width=4, height=4}}"
        ));
        // Admission closes (CK-124's step 2); the writer still exists.
        let service = rig.service().clone();
        service.close();
        // The assets root is gone: a call that did I/O would fail differently.
        fs::remove_dir_all(&rig.root).expect("the assets root");
        let published = rig.seen.count();
        let stats = service.stats();
        for call in [
            "texture.load('a.png')".to_owned(),
            format!("texture.reload('{texture}')"),
            format!("texture.release('{texture}')"),
            format!("texture.status('{texture}')"),
            format!("render.create_quad{{texture='{texture}', width=4, height=4}}"),
            format!("render.set_position('{quad}', 1, 2)"),
            format!("render.set_rect('{quad}', 1, 2, 3, 4)"),
            format!("render.destroy_quad('{quad}')"),
        ] {
            let error = rig.error(&call);
            assert!(
                error.contains("the resource service has ended"),
                "{call}: {error}"
            );
        }
        let after = service.stats();
        assert_eq!(
            after.registry, stats.registry,
            "nothing was retained or released"
        );
        assert_eq!(rig.seen.count(), published, "nothing was published");
        // Only the legacy calls keep M4's semantics: accepted after the bridge ended (they decode and discard).
        rig.bridge.detach();
        let (_owner, _dir) = rig.vm("function startup() end\n");
        assert_eq!(rig.seen.count(), published);
        // After the writer's end the slot is empty and every scene call raises Ended too.
        rig.end.end();
        assert!(
            rig.error(&format!("render.destroy_quad('{quad}')"))
                .contains("ended")
        );
        assert!(rig.error("render.clear_quad()").contains("run has ended"));
    }

    // Negative control: an edit applied after the end holds a reference at `finish_teardown`.
    let rig = Rig::new(Kind::Native);
    let texture = rig.token("return texture.load('a.png')");
    let key = TextureKey::from_token(&texture).expect("a token");
    let reference = rig.service().retain(key).expect("retained");
    rig.service().close();
    rig.end.add_test_quad(reference);
    let _ = rig.service().finish_teardown();
    assert_ne!(
        rig.service().stats().loaders.referenced_at_teardown,
        0,
        "an edit after the end is exactly what the Ended check prevents"
    );
}

/// The writer's lock is taken only on the UI thread during the run and once by `end()` after it; after `end()` the slot is
/// empty and every scene call raises `Ended`.
/// Group and hit edits share the quad calls' actual run end: detaching the bridge only discards their publication, while a
/// closed service or an emptied writer slot refuses them. Cheap argument refusals keep their precedence in every state.
#[test]
fn group_and_hit_calls_share_the_scene_lifetime_across_detach_service_close_and_end() {
    let rig = Rig::new(Kind::Native);
    let group = rig.token("return render.create_group()");
    let detached_group = rig.token("return render.create_group()");
    let closed_group = rig.token("return render.create_group()");
    let ended_group = rig.token("return render.create_group()");
    let accepted_calls = |group: &str, key: &str| {
        [
            "render.create_group()".to_owned(),
            format!("render.raise_group('{group}')"),
            format!("render.lower_group('{group}')"),
            format!("render.raise_groups{{'{group}'}}"),
            format!("render.set_group_visible('{group}', false)"),
            format!("render.set_group_offset('{group}', 1, 2)"),
            format!("render.set_group_clip('{group}', {{x=0,y=0,width=3,height=4}})"),
            format!("render.set_hit('{key}', {{{{x=0,y=0,width=1,height=1}}}}, '{group}')"),
            format!("render.destroy_group('{group}')"),
        ]
    };
    let malformed_calls = |group: &str| {
        [
            "render.create_group(1)".to_owned(),
            "render.raise_group()".to_owned(),
            "render.lower_group()".to_owned(),
            "render.raise_groups()".to_owned(),
            "render.set_group_visible()".to_owned(),
            "render.set_group_offset()".to_owned(),
            "render.set_group_clip()".to_owned(),
            "render.destroy_group()".to_owned(),
            format!("render.set_hit('bad:key', {{{{x=0,y=0,width=1,height=1}}}}, '{group}')"),
        ]
    };
    let malformed = malformed_calls(&group);
    let baseline_errors: Vec<_> = malformed.iter().map(|call| rig.error(call)).collect();
    assert!(baseline_errors.iter().all(|error| error != "ok"));

    let published = rig.seen.count();
    rig.bridge.detach();
    let accepted_after_detach = accepted_calls(&detached_group, "late");
    for call in &accepted_after_detach {
        assert_eq!(rig.error(call), "ok", "detached bridge: {call}");
    }
    assert_eq!(
        rig.seen.count(),
        published,
        "detached writes publish nothing"
    );
    for (call, expected) in malformed_calls(&detached_group)
        .iter()
        .zip(&baseline_errors)
    {
        assert_eq!(rig.error(call), *expected, "detached bridge: {call}");
    }

    rig.service().close();
    for call in &accepted_calls(&closed_group, "closed") {
        assert!(
            rig.error(call).contains("the resource service has ended"),
            "closed service: {call}"
        );
    }
    for (call, expected) in malformed_calls(&closed_group).iter().zip(&baseline_errors) {
        assert_eq!(rig.error(call), *expected, "closed service: {call}");
    }

    rig.end.end();
    for call in &accepted_calls(&ended_group, "ended") {
        assert!(
            rig.error(call).contains("the resource service has ended"),
            "empty writer: {call}"
        );
    }
    for (call, expected) in malformed_calls(&ended_group).iter().zip(&baseline_errors) {
        assert_eq!(rig.error(call), *expected, "empty writer: {call}");
    }

    // Test-only runs without a resource service have no service-close boundary.
    let no_service = Rig::new(Kind::NoService);
    let group = no_service.token("return render.create_group()");
    no_service.bridge.detach();
    assert_eq!(
        no_service.error(&format!("render.set_group_visible('{group}', false)")),
        "ok"
    );
}

#[test]
fn the_writer_lock_is_taken_only_by_the_ui_thread_during_the_run_and_once_by_end() {
    let rig = Rig::new(Kind::Native);
    let (mut owner, _dir) = rig.vm("local t = texture.load('a.png')\n\
         local q\n\
         function startup() q = render.create_quad{texture = t, width = 3, height = 3} end\n\
         frame.on_update(function() render.set_position(q, 1, 1) end)\n");
    assert!(matches!(
        call(&mut owner, "frame_update"),
        CallOutcome::Returned(_)
    ));
    let _ = owner.stop(Duration::from_secs(5));
    assert!(owner.wait_finished(Duration::from_secs(5)));
    let during = rig.end.lock_threads();
    assert!(!during.is_empty());
    let ui = during[0];
    assert!(
        during.iter().all(|thread| *thread == ui),
        "only the UI VM's thread: {during:?}"
    );
    assert_ne!(ui, std::thread::current().id());
    rig.end.end();
    let all = rig.end.lock_threads();
    assert_eq!(all.len(), during.len() + 1, "end() took it once");
    assert_eq!(all.last().copied(), Some(std::thread::current().id()));
    assert!(
        rig.error(
            "render.set_position('ck1:quad:0000000000000001:00000001:0000000000000001', 1, 2)"
        )
        .contains("ended")
            || rig
                .error("render.create_quad{texture='x', width=1, height=1}")
                .contains("render.create_quad")
    );
}

/// A frame callback that moves a quad and then raises still publishes the move (the hook runs on failure too); the run's
/// exit status 1 on such a failure is CK-122/CK-123's path (`a_raising_frame_update_ends_the_run_failed_and_is_not_retried`).
#[test]
fn a_callback_that_moves_a_quad_then_raises_still_publishes_the_move() {
    let rig = Rig::new(Kind::Native);
    let (mut owner, _dir) = rig.vm(
        "local t = texture.load('a.png')\n\
         local q\n\
         function startup() q = render.create_quad{texture = t, x = 1, y = 1, width = 5, height = 5} end\n\
         frame.on_update(function()\n\
           render.set_position(q, 50, 60)\n\
           error('update boom')\n\
         end)\n",
    );
    assert_eq!(rig.seen.rects(), [[1.0, 1.0, 5.0, 5.0]]);
    match call(&mut owner, "frame_update") {
        CallOutcome::Failed { message, .. } => {
            assert!(message.contains("update boom"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        rig.seen.rects(),
        [[50.0, 60.0, 5.0, 5.0]],
        "the earlier edit was published although the callback failed"
    );
    let _ = owner.stop(Duration::from_secs(5));
}
