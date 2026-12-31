//! Texture loading/release, argument/tint error handling, and quad lifecycle tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// texture
// ---------------------------------------------------------------------------------------------

/// `load` returns a token at once, even for a file that is not there; the failure arrives in `status`. Negative control: a
/// `load` that opened the file at the call would raise instead of returning a token.
#[test]
fn texture_load_returns_a_token_at_once_and_a_missing_file_fails_later_in_status() {
    let rig = Rig::new(Kind::Native);
    let values = rig.run(
        "local t = texture.load('missing.png')\n\
         local s = texture.status(t)\n\
         return t, s.state, s.requested, s.shown == nil, s.committed == nil",
    );
    let key = TextureKey::from_token(string(values[0].as_ref())).expect("a texture token");
    assert_eq!(string(values[1].as_ref()), "pending");
    assert_eq!(integer(values[2].as_ref()), 1);
    assert_eq!(
        values[3],
        Some(ConfigValue::Bool(true)),
        "no shown revision"
    );
    assert_eq!(
        values[4],
        Some(ConfigValue::Bool(true)),
        "no committed revision"
    );
    rig.run_jobs();
    let after = rig.run(&format!(
        "local s = texture.status('{}')\nreturn s.state, s.error, s.error_revision, s.shown == nil",
        string(values[0].as_ref())
    ));
    assert_eq!(string(after[0].as_ref()), "failed");
    assert!(
        string(after[1].as_ref()).contains("missing.png"),
        "the error names the file: {after:?}"
    );
    assert_eq!(integer(after[2].as_ref()), 1);
    assert!(rig.service().status(key).is_ok());
}

/// A real file: pending → uploading → ready natively (the test plays the backend), `cpu_ready` and never `ready` headless;
/// `reload` returns increasing revisions and each is shown in turn.
#[test]
fn a_real_file_goes_pending_uploading_ready_natively_and_cpu_ready_headless_and_reload_counts_up() {
    let rig = Rig::new(Kind::Native);
    let token = rig.token("return texture.load('a.png')");
    let state = |rig: &Rig| {
        rig.run(&format!(
            "local s = texture.status('{token}')\nreturn s.state, s.requested, s.committed, s.shown, s.width, s.height"
        ))
    };
    assert_eq!(string(state(&rig)[0].as_ref()), "pending");
    rig.run_jobs();
    let uploading = state(&rig);
    assert_eq!(string(uploading[0].as_ref()), "uploading");
    assert_eq!(uploading[3], None, "nothing is shown before adoption");
    rig.adopt_all();
    let ready = state(&rig);
    assert_eq!(string(ready[0].as_ref()), "ready");
    assert_eq!(
        (
            integer(ready[1].as_ref()),
            integer(ready[2].as_ref()),
            integer(ready[3].as_ref())
        ),
        (1, 1, 1)
    );
    assert_eq!(
        (integer(ready[4].as_ref()), integer(ready[5].as_ref())),
        (8, 4)
    );
    for wanted in [2, 3] {
        let revision = rig.run(&format!("return texture.reload('{token}')"));
        assert_eq!(
            integer(revision[0].as_ref()),
            wanted,
            "increasing revisions"
        );
        rig.run_jobs();
        rig.adopt_all();
        assert_eq!(
            integer(state(&rig)[3].as_ref()),
            wanted,
            "the revision is shown in turn"
        );
    }

    let headless = Rig::new(Kind::Headless);
    let token = headless.token("return texture.load('a.png')");
    headless.run_jobs();
    let states = headless.run(&format!(
        "local s = texture.status('{token}')\nreturn s.state"
    ));
    assert_eq!(
        string(states[0].as_ref()),
        "cpu_ready",
        "headless never reaches ready"
    );
}

/// A released token is stale for every use; a second release is an error; none of it changes the service.
#[test]
fn release_makes_every_use_stale_and_a_second_release_is_an_error() {
    let rig = Rig::new(Kind::Native);
    let token = rig.token("return texture.load('a.png')");
    assert_eq!(rig.error(&format!("texture.release('{token}')")), "ok");
    for call in [
        format!("texture.release('{token}')"),
        format!("texture.status('{token}')"),
        format!("texture.reload('{token}')"),
        format!("render.create_quad{{texture='{token}', width=1, height=1}}"),
    ] {
        let error = rig.error(&call);
        assert_ne!(error, "ok", "{call}");
        let name: String = call
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
            .collect();
        assert!(error.starts_with(&format!("{name}:")), "{call}: {error}");
        assert!(error.contains("no longer usable"), "{call}: {error}");
    }
}

/// Every argument error is an ordinary catchable error starting with the function's name, and none changes anything: the
/// registry, the job slots and the scene stay as they were. Negative control: a validation that ran after the admission
/// would leave a registered resource behind (`registry.live` would grow).
#[test]
fn argument_errors_are_catchable_name_the_function_and_change_nothing() {
    let rig = Rig::new(Kind::Native);
    let other = Rig::new(Kind::Native);
    let foreign = other.token("return texture.load('a.png')");
    let texture = rig.token("return texture.load('a.png')");
    let quad = rig.token(&format!(
        "return render.create_quad{{texture='{texture}', width=4, height=4}}"
    ));
    let before = rig.service().stats();
    let long_name = "x".repeat(1025);
    let long_token = "a".repeat(65);
    let cases: Vec<(String, &str)> = vec![
        ("texture.load(5)".to_owned(), "texture.load: "),
        ("texture.load()".to_owned(), "texture.load: "),
        ("texture.load('a.png', 1)".to_owned(), "texture.load: "),
        ("texture.load('../a.png')".to_owned(), "texture.load: "),
        (format!("texture.load('{long_name}')"), "texture.load: "),
        ("texture.reload(5)".to_owned(), "texture.reload: "),
        ("texture.reload('nonsense')".to_owned(), "texture.reload: "),
        (
            format!("texture.reload('{long_token}')"),
            "texture.reload: ",
        ),
        (format!("texture.reload('{quad}')"), "texture.reload: "),
        (format!("texture.status('{quad}')"), "texture.status: "),
        (format!("texture.release('{quad}')"), "texture.release: "),
        (format!("texture.status('{foreign}')"), "texture.status: "),
        (format!("texture.reload('{foreign}')"), "texture.reload: "),
        ("render.create_quad(5)".to_owned(), "render.create_quad: "),
        ("render.create_quad{}".to_owned(), "render.create_quad: "),
        (
            format!("render.create_quad{{texture='{texture}'}}"),
            "render.create_quad: ",
        ),
        (
            format!("render.create_quad{{texture='{texture}', width=4, height=4, extra=1}}"),
            "render.create_quad: ",
        ),
        (
            format!("render.create_quad{{texture='{texture}', width=0, height=4}}"),
            "render.create_quad: ",
        ),
        (
            format!("render.create_quad{{texture='{texture}', width=4, height=4, x=1/0}}"),
            "render.create_quad: ",
        ),
        (
            format!("render.create_quad{{texture='{quad}', width=4, height=4}}"),
            "render.create_quad: ",
        ),
        (
            format!("render.create_quad{{texture='{foreign}', width=4, height=4}}"),
            "render.create_quad: ",
        ),
        (
            format!("render.set_position('{quad}', 1)"),
            "render.set_position: ",
        ),
        (
            format!("render.set_position('{quad}', 'x', 2)"),
            "render.set_position: ",
        ),
        (
            format!("render.set_position('{quad}', 0/0, 2)"),
            "render.set_position: ",
        ),
        (
            format!("render.set_position('{texture}', 1, 2)"),
            "render.set_position: ",
        ),
        (
            format!("render.set_rect('{quad}', 1, 2, 0, 4)"),
            "render.set_rect: ",
        ),
        (
            format!("render.set_rect('{quad}', 1, 2, 3)"),
            "render.set_rect: ",
        ),
        (
            format!("render.destroy_quad('{texture}')"),
            "render.destroy_quad: ",
        ),
        ("render.destroy_quad()".to_owned(), "render.destroy_quad: "),
    ];
    for (call, prefix) in &cases {
        let error = rig.error(call);
        assert_ne!(error, "ok", "{call}");
        assert!(error.starts_with(prefix), "{call}: {error}");
    }
    let after = rig.service().stats();
    assert_eq!(
        after.registry.live, before.registry.live,
        "no resource was added or kept"
    );
    assert_eq!(after.jobs.reserved, before.jobs.reserved);
    assert_eq!(after.metadata.reserved, before.metadata.reserved);
}

#[test]
fn set_tint_errors_are_catchable_and_leave_the_scene_unchanged() {
    let rig = Rig::new(Kind::Native);
    let texture = rig.token("return texture.load('a.png')");
    let quad = rig.token(&format!(
        "return render.create_quad{{texture='{texture}', width=4, height=4}}"
    ));
    let before = (rig.seen.count(), rig.seen.tints());
    for (call, prefix) in [
        (
            format!("render.create_quad{{texture='{texture}', width=4, height=4, tint=12}}"),
            "render.create_quad:",
        ),
        (
            format!("render.create_quad{{texture='{texture}', width=4, height=4, tint='#12xz00'}}"),
            "render.create_quad:",
        ),
        (
            format!("render.set_tint('{quad}', '#12xz00')"),
            "render.set_tint:",
        ),
        (format!("render.set_tint('{quad}', 12)"), "render.set_tint:"),
        (
            format!("render.set_tint('{texture}', '#ffffff')"),
            "render.set_tint:",
        ),
    ] {
        let error = rig.error(&call);
        assert!(error.starts_with(prefix), "{call}: {error}");
        assert_eq!((rig.seen.count(), rig.seen.tints()), before);
    }
}

// ---------------------------------------------------------------------------------------------
// render: quads and publication
// ---------------------------------------------------------------------------------------------

/// Create, move, resize and destroy with their tokens; the frame published after a callback has the quads in creation order;
/// however many edits a callback makes, it publishes one frame. Negative control: a scene that copied itself per call would
/// publish once per edit (the count of snapshots would be the number of edits).
#[test]
fn quads_are_created_moved_resized_and_destroyed_and_a_callback_publishes_one_frame() {
    let rig = Rig::new(Kind::Native);
    let attached = rig.seen.count();
    let (mut owner, _dir) = rig.vm("local image = texture.load('a.png')\n\
         local first, second\n\
         function startup()\n\
           first = render.create_quad{texture = image, x = 1, y = 2, width = 10, height = 20, tint = '#6e130f80'}\n\
           second = render.create_quad{texture = image, width = 30, height = 40}\n\
         end\n\
         frame.on_update(function()\n\
           render.set_position(first, 5, 6)\n\
           render.set_rect(second, 7, 8, 9, 10)\n\
           render.set_position(first, 11, 12)\n\
           render.set_position(second, 13, 14)\n\
           render.set_tint(second, '#4fb3c8')\n\
         end)\n\
         window.on_opened(function() render.destroy_quad(first) end)\n");
    // startup(): two creations, one frame, painter order = creation order, x and y default to 0.
    assert_eq!(
        rig.seen.count(),
        attached + 1,
        "startup published one frame"
    );
    assert_eq!(
        rig.seen.rects(),
        [[1.0, 2.0, 10.0, 20.0], [0.0, 0.0, 30.0, 40.0]]
    );
    assert_eq!(rig.seen.tints(), [[55, 10, 8, 128], [255; 4]]);
    // One callback, four edits, one frame.
    assert!(matches!(
        call(&mut owner, "frame_update"),
        CallOutcome::Returned(_)
    ));
    assert_eq!(
        rig.seen.count(),
        attached + 2,
        "four edits published one frame"
    );
    assert_eq!(
        rig.seen.rects(),
        [[11.0, 12.0, 10.0, 20.0], [13.0, 14.0, 9.0, 10.0]]
    );
    assert_eq!(rig.seen.tints(), [[55, 10, 8, 128], [79, 179, 200, 255]]);
    // A callback that edits nothing publishes nothing.
    assert!(matches!(
        call(&mut owner, "window_nothing"),
        CallOutcome::NotRegistered
    ));
    assert_eq!(rig.seen.count(), attached + 2);
    // Destroy: the quad leaves the next frame, the other keeps its place.
    assert!(matches!(
        call(&mut owner, "opened"),
        CallOutcome::Returned(_)
    ));
    assert_eq!(rig.seen.count(), attached + 3);
    assert_eq!(rig.seen.rects(), [[13.0, 14.0, 9.0, 10.0]]);
    assert_eq!(rig.seen.tints(), [[79, 179, 200, 255]]);
    let _ = owner.stop(Duration::from_secs(5));
}

/// A quad of a released texture keeps drawing (its retained reference) and blocks the texture's retirement until the quad is
/// destroyed. Negative control: if `release` ended the quad's reference too, the entry would retire at once.
#[test]
fn a_quad_of_a_released_texture_keeps_drawing_and_blocks_retirement_until_destroyed() {
    let rig = Rig::new(Kind::Native);
    let image = rig.token("return texture.load('a.png')");
    let quad = rig.token(&format!(
        "return render.create_quad{{texture='{image}', width=8, height=4}}"
    ));
    assert_eq!(rig.error(&format!("texture.release('{image}')")), "ok");
    let live = rig.service().stats().registry;
    assert_eq!(
        (live.live, live.retiring),
        (1, 0),
        "the quad's reference keeps the entry live: {live:?}"
    );
    assert!(
        rig.error(&format!("texture.status('{image}')"))
            .contains("no longer usable")
    );
    assert_eq!(
        rig.error(&format!("render.set_position('{quad}', 3, 4)")),
        "ok",
        "the quad is still usable"
    );
    assert_eq!(rig.error(&format!("render.destroy_quad('{quad}')")), "ok");
    let _ = rig.service().maintain(16);
    let after = rig.service().stats().registry;
    assert_eq!(
        after.live, 0,
        "once the quad is gone nothing holds the entry: {after:?}"
    );
}
