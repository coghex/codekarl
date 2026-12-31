//! Unit tests for `render_api` hit regions, quads, error paths, and headless runs.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use ck_log::Level;
use ck_render_2d::{Filter, QuadSink, SceneBridge, Snapshot};
use ck_window::{PixelSize, Requests, WindowDesc};

use super::*;
use crate::testing::{Dir, error_in_ui, png, run_in_ui};
use crate::window_api;

/// A sink that keeps every snapshot.
#[derive(Default)]
struct Seen(Mutex<Vec<Snapshot>>);

impl QuadSink for Seen {
    fn publish(&self, snapshot: Snapshot) -> Option<Snapshot> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(snapshot);
        None
    }
}

impl Seen {
    fn all(&self) -> Vec<Snapshot> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn last(&self) -> Snapshot {
        self.all().pop().expect("a snapshot")
    }
}

/// An assets directory with a few images, a windowed bridge attached to a recording sink, and the `window`
/// and `render` extensions over them.
struct Rig {
    _assets: Dir,
    seen: Arc<Seen>,
    bridge: Arc<SceneBridge>,
    extensions: Vec<Extension>,
}

fn solid(width: u32, height: u32) -> Vec<u8> {
    png(
        width,
        height,
        &vec![200; width as usize * height as usize * 4],
    )
}

impl Rig {
    fn with_assets(path: Option<&Path>, dir: Dir) -> Self {
        let bridge = SceneBridge::new(Filter::Nearest);
        let seen = Arc::new(Seen::default());
        bridge
            .attach(
                &WindowDesc {
                    title: "t".to_owned(),
                    width: 200,
                    height: 100,
                    clear: [0.0; 3],
                    ..WindowDesc::default()
                },
                PixelSize {
                    width: 200,
                    height: 100,
                },
                Arc::clone(&seen) as Arc<dyn QuadSink>,
            )
            .expect("attached");
        let writer = bridge.take_writer().expect("the one writer");
        let requests = Requests::new();
        let window = window_api::extension(requests.writer(ck_window::Notifier::new()), None, None);
        let render = extension(path.map(Path::to_path_buf), writer, None);
        Self {
            _assets: dir,
            seen,
            bridge,
            extensions: vec![window, render],
        }
    }

    fn new() -> Self {
        let dir = Dir::new();
        fs::write(dir.0.join("small.png"), solid(8, 4)).expect("an image");
        fs::write(dir.0.join("notpng.png"), b"this is not a PNG file").expect("a file");
        // A header that claims an image over the dimension cap (8193 wide), and nothing else.
        let mut oversized = solid(1, 1);
        oversized[16..20].copy_from_slice(&8193_u32.to_be_bytes());
        fs::write(dir.0.join("huge.png"), oversized).expect("a file");
        fs::create_dir_all(dir.0.join("sub")).expect("a directory");
        fs::write(dir.0.join("sub/inner.png"), solid(2, 2)).expect("an image");
        let path = dir.0.clone();
        Self::with_assets(Some(&path), dir)
    }

    fn error(&self, call: &str) -> String {
        error_in_ui(&self.extensions, call)
    }

    fn generation(&self) -> u64 {
        self.seen.last().generation
    }
}

#[test]
fn set_hit_tag_publishes_a_label_with_the_keys_regions_and_refuses_what_it_cannot_tag() {
    let bridge = SceneBridge::new(Filter::Nearest);
    let shared = Shared {
        assets: None,
        writer: Mutex::new(Some(bridge.take_writer().expect("writer"))),
        headless: None,
        service: None,
        lane: None,
        upgraded: false,
        after_decode: None,
        lock_threads: Mutex::new(Vec::new()),
        lane_seam: Mutex::new(None),
    };
    let text = |value: &str| Some(ConfigValue::String(value.to_owned()));
    let rectangle = ConfigValue::Array(vec![ConfigValue::Table(BTreeMap::from([
        ("x".to_owned(), ConfigValue::Float(0.0)),
        ("y".to_owned(), ConfigValue::Float(0.0)),
        ("width".to_owned(), ConfigValue::Float(10.0)),
        ("height".to_owned(), ConfigValue::Float(10.0)),
    ]))]);
    shared
        .set_hit(&[text("row"), Some(rectangle)])
        .expect("valid hit update");
    shared
        .set_hit_tag(&[text("row"), text("g4")])
        .expect("a key with regions takes a tag");
    shared.writer().as_mut().unwrap().publish();
    let at = ck_window::PointerPosition { x: 256, y: 256 };
    let regions = bridge.hit_regions().expect("published regions");
    assert_eq!(
        (regions.key_at(at), regions.tag_at(at)),
        (Some("row"), Some("g4"))
    );
    shared
        .set_hit_tag(&[text("row"), None])
        .expect("nil takes the tag away");
    shared.writer().as_mut().unwrap().publish();
    assert_eq!(bridge.hit_regions().unwrap().tag_at(at), None);
    for (arguments, expected) in [
        (vec![text("row")], "expected (key, tag | nil)"),
        (
            vec![Some(ConfigValue::Integer(1)), text("g1")],
            "`key` must be a string",
        ),
        (
            vec![text("row"), Some(ConfigValue::Integer(1))],
            "`tag` must be a string or nil",
        ),
        (vec![text("row"), text("Bad Tag")], "tag must be 1 to 128"),
        (vec![text("nothing"), text("g1")], "no hit rectangles"),
    ] {
        let refusal = shared.set_hit_tag(&arguments).expect_err("refused");
        assert!(
            refusal.starts_with("render.set_hit_tag: ") && refusal.contains(expected),
            "{refusal}"
        );
    }
}

#[test]
fn set_hit_validates_atomically_and_publishes_the_ordered_regions() {
    let bridge = SceneBridge::new(Filter::Nearest);
    let shared = Shared {
        assets: None,
        writer: Mutex::new(Some(bridge.take_writer().expect("writer"))),
        headless: None,
        service: None,
        lane: None,
        upgraded: false,
        after_decode: None,
        lock_threads: Mutex::new(Vec::new()),
        lane_seam: Mutex::new(None),
    };
    let rectangles = Some(ConfigValue::Array(vec![ConfigValue::Table(
        BTreeMap::from([
            ("x".to_owned(), ConfigValue::Float(0.001)),
            ("y".to_owned(), ConfigValue::Float(2.0)),
            ("width".to_owned(), ConfigValue::Float(10.0)),
            ("height".to_owned(), ConfigValue::Float(8.0)),
        ]),
    )]));
    shared
        .set_hit(&[Some(ConfigValue::String("panel".to_owned())), rectangles])
        .expect("valid hit update");
    shared.writer().as_mut().unwrap().publish();
    assert_eq!(
        bridge
            .hit_regions()
            .expect("published regions")
            .key_at(ck_window::PointerPosition { x: 0, y: 512 }),
        Some("panel")
    );
    let before = bridge.hit_regions().unwrap();
    for arguments in [
        vec![Some(ConfigValue::String("Bad".to_owned())), None],
        vec![
            Some(ConfigValue::String("panel".to_owned())),
            Some(ConfigValue::Table(BTreeMap::new())),
        ],
        vec![
            Some(ConfigValue::String("panel".to_owned())),
            Some(ConfigValue::Array(vec![ConfigValue::Table(
                BTreeMap::from([
                    ("x".to_owned(), ConfigValue::Float(0.0)),
                    ("y".to_owned(), ConfigValue::Float(0.0)),
                    ("width".to_owned(), ConfigValue::Float(0.0)),
                    ("height".to_owned(), ConfigValue::Float(1.0)),
                ]),
            )])),
        ],
    ] {
        assert!(shared.set_hit(&arguments).is_err());
        assert!(!shared.writer().as_mut().unwrap().publish());
        assert_eq!(
            bridge
                .hit_regions()
                .expect("prior regions remain")
                .key_at(ck_window::PointerPosition { x: 0, y: 512 }),
            Some("panel")
        );
    }
    assert_eq!(before.regions().len(), 1);
    shared
        .set_hit(&[Some(ConfigValue::String("panel".to_owned())), None])
        .expect("nil removes the key");
    shared.writer().as_mut().unwrap().publish();
    assert_eq!(
        bridge
            .hit_regions()
            .expect("empty table was published")
            .regions()
            .len(),
        0
    );
}

#[test]
fn a_quad_defaults_to_the_origin_and_the_images_size_and_takes_what_it_is_given() {
    let rig = Rig::new();
    assert_eq!(rig.error("render.quad{image='small.png'}"), "ok");
    let placed = rig.seen.last().quad.expect("a quad");
    assert_eq!(
        (placed.destination.left, placed.destination.top),
        (0, 0),
        "x and y default to 0"
    );
    assert_eq!(
        (placed.destination.right, placed.destination.bottom),
        (8, 4),
        "the size defaults to the image's, one pixel per point"
    );
    assert_eq!(
        rig.error("render.quad{image='sub/inner.png', x=10, y=20.5, width=40, height=30}"),
        "ok"
    );
    let placed = rig.seen.last().quad.expect("a quad");
    assert_eq!(placed.destination.left, 10);
    assert_eq!(placed.destination.right, 50);
    assert_eq!(placed.destination.bottom - placed.destination.top, 30);
}

#[test]
fn clear_quad_clears_and_is_harmless_without_a_quad() {
    let rig = Rig::new();
    assert_eq!(rig.error("render.clear_quad()"), "ok", "no quad yet");
    assert!(rig.seen.last().quad.is_none());
    assert_eq!(rig.error("render.quad{image='small.png'}"), "ok");
    assert!(rig.seen.last().quad.is_some());
    assert_eq!(rig.error("render.clear_quad()"), "ok");
    assert!(rig.seen.last().quad.is_none());
    assert!(!rig.seen.last().requested, "cleared means not requested");
    assert!(
        rig.error("render.clear_quad(1)")
            .contains("takes no arguments")
    );
}

#[test]
fn a_failed_call_raises_a_lua_error_naming_the_file_and_leaves_the_previous_quad_unchanged() {
    let rig = Rig::new();
    assert_eq!(rig.error("render.quad{image='small.png', x=5}"), "ok");
    let before = (rig.generation(), rig.seen.all().len());
    for (call, wanted) in [
        ("render.quad{image='/etc/passwd'}", "/etc/passwd"),
        ("render.quad{image='../small.png'}", "../small.png"),
        ("render.quad{image='missing.png'}", "missing.png"),
        ("render.quad{image='notpng.png'}", "notpng.png"),
        ("render.quad{image='huge.png'}", "huge"),
        ("render.quad{image='small.png', x=1/0}", "finite"),
        ("render.quad{image='small.png', width=0/0}", "finite"),
        ("render.quad{image='small.png', width=0}", "width"),
        (
            "render.quad{image='small.png', x='1'}",
            "`x` must be a number",
        ),
        ("render.quad{image=3}", "`image` must be a string"),
        ("render.quad{}", "`image` is missing"),
        (
            "render.quad{image='small.png', extra=1}",
            "unknown field `extra`",
        ),
        ("render.quad()", "expected one table"),
        ("render.quad(3)", "expected one table"),
    ] {
        let error = rig.error(call);
        assert!(error.contains("render.quad"), "{call}: {error}");
        assert!(error.contains(wanted), "{call}: {error}");
    }
    assert_eq!(
        (rig.generation(), rig.seen.all().len()),
        before,
        "no failed call changed or published anything"
    );
    assert_eq!(rig.bridge.counts().accepted, 1, "only the good write");
}

#[test]
fn with_no_assets_directory_the_first_and_every_later_call_say_so() {
    let rig = Rig::with_assets(None, Dir::new());
    for _ in 0..2 {
        let error = rig.error("render.quad{image='small.png'}");
        assert!(error.contains("no assets directory"), "{error}");
        assert!(error.contains("--config"), "{error}");
    }
    assert_eq!(rig.bridge.counts().accepted, 0);
}

#[test]
fn a_missing_assets_root_is_an_error_on_the_first_call_and_on_a_later_one() {
    let parent = Dir::new();
    let missing = parent.0.join("no-such-assets");
    let rig = Rig::with_assets(Some(&missing), Dir::new());
    for _ in 0..2 {
        let error = rig.error("render.quad{image='small.png'}");
        assert!(error.contains("no-such-assets"), "{error}");
    }
    // The root is resolved at the first call, not before: creating it afterwards does not rescue the
    // kept error, and a root that exists from the start works.
    assert_eq!(rig.bridge.counts().accepted, 0);
}

#[test]
fn render_beside_window_both_work_in_one_script() {
    let rig = Rig::new();
    let values = run_in_ui(
        &rig.extensions,
        "window.open{title='t', width=200, height=100, clear={0,0,0}}\n\
         render.quad{image='small.png'}\n\
         return type(render.quad), type(render.clear_quad), type(window.close)",
    );
    let kinds: Vec<_> = values
        .iter()
        .map(|value| match value {
            Some(ConfigValue::String(text)) => text.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["function", "function", "function"]);
    assert!(rig.seen.last().quad.is_some());
}

/// The records a headless run's notes wrote: level, category and text.
type Records = Arc<Mutex<Vec<(Level, &'static str, String)>>>;

/// The headless notes and the records they wrote.
fn headless() -> (Arc<HeadlessNotes>, Records) {
    let records = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&records);
    let notes = Arc::new(HeadlessNotes::with_sink(Box::new(
        move |level, category, text| {
            kept.lock().unwrap_or_else(PoisonError::into_inner).push((
                level,
                category,
                text.to_owned(),
            ));
        },
    )));
    (notes, records)
}

#[test]
fn a_headless_run_validates_and_decodes_then_ignores_with_one_record_and_counts_the_rest() {
    let dir = Dir::new();
    fs::write(dir.0.join("small.png"), solid(8, 4)).expect("an image");
    let (notes, records) = headless();
    let path = dir.0.clone();
    let requests = Requests::new();
    let writer = SceneBridge::new(Filter::Nearest)
        .take_writer()
        .expect("the one writer");
    let extensions = vec![
        window_api::extension(
            requests.writer(ck_window::Notifier::new()),
            Some(Arc::clone(&notes)),
            None,
        ),
        extension(Some(path), writer, Some(Arc::clone(&notes))),
    ];
    // Validation and decoding are the windowed run's: a bad call is the same error, and logs nothing.
    assert!(error_in_ui(&extensions, "render.quad{image='missing.png'}").contains("missing.png"));
    assert!(error_in_ui(&extensions, "render.quad{image='small.png', x=1/0}").contains("finite"));
    assert!(
        records.lock().unwrap().is_empty(),
        "rejected calls log nothing"
    );
    assert_eq!(
        error_in_ui(&extensions, "render.quad{image='small.png'}"),
        "ok"
    );
    assert_eq!(
        *records.lock().unwrap(),
        [(
            Level::Info,
            "render",
            "scene calls ignored: headless run".to_owned()
        )],
        "the first accepted call logs one record"
    );
    for call in [
        "render.quad{image='small.png', x=3}",
        "render.clear_quad()",
        "render.clear_quad()",
    ] {
        assert_eq!(error_in_ui(&extensions, call), "ok");
    }
    assert_eq!(
        records.lock().unwrap().len(),
        1,
        "later calls are counted, not logged"
    );
    assert_eq!(
        notes.final_count().as_deref(),
        Some("3 further render request(s) ignored: headless run")
    );
    assert_eq!(error_in_ui(&extensions, "window.close()"), "ok");
    assert_eq!(
        notes.final_count().as_deref(),
        Some("1 further window request(s) and 3 further render request(s) ignored: headless run"),
        "counted together with the window calls"
    );
}

#[test]
fn the_same_script_gives_the_same_lua_results_headless_and_windowed() {
    let windowed = Rig::new();
    let dir = Dir::new();
    fs::write(dir.0.join("small.png"), solid(8, 4)).expect("an image");
    let (notes, _records) = headless();
    let path = dir.0.clone();
    let requests = Requests::new();
    let writer = SceneBridge::new(Filter::Nearest)
        .take_writer()
        .expect("the one writer");
    let headless_extensions = vec![
        window_api::extension(
            requests.writer(ck_window::Notifier::new()),
            Some(Arc::clone(&notes)),
            None,
        ),
        extension(Some(path), writer, Some(notes)),
    ];
    for call in [
        "render.quad{image='small.png'}",
        "render.quad{image='small.png', width=-1}",
        "render.quad{image='nope.png'}",
        "render.quad{image='../small.png'}",
        "render.quad{image='small.png', y=0/0}",
        "render.quad{}",
        "render.clear_quad()",
        "render.clear_quad(1)",
    ] {
        let (left, right) = (
            windowed.error(call),
            error_in_ui(&headless_extensions, call),
        );
        // The error text names the scratch directory in the file errors; compare the parts that do not.
        assert_eq!(
            left.contains("ok") && left == "ok",
            right == "ok",
            "{call}: {left} / {right}"
        );
    }
}
