//! CK-125: the Lua texture, quad and frame API of the UI VM, over real UI VMs without a window.
//!
//! A rig composes what the application composes for a mode: a bridge with a recording sink, a resource service (stepped by
//! the test as the backend and the loaders), the `render`, `texture` and `frame` extensions, and the completion hook that
//! publishes the scene. Each test names its negative control.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ck_lua::{CallOutcome, ConfigValue, Extension, VmOwner, VmSettings};
use ck_render_2d::{Filter, QuadSink, SceneBridge, Snapshot};
use ck_resources::{
    Assets, CommitOutcome, Mode, ResourceLimits, ResourceService, ServiceWakes, TextureKey,
};
use ck_window::{Notifier, PixelSize, Requests, UpdateSettings, WindowDesc};

use crate::frame_api::{self, FrameBackend, FrameRegistration};
use crate::render_api::{self, RenderEnd};
use crate::testing::{Dir, VM_WAIT, error_in_ui, png, run_in_ui, start_vm};
use crate::texture_api;
use crate::window_api::{self, HeadlessNotes};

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
    fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    fn last(&self) -> Snapshot {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .cloned()
            .expect("a snapshot")
    }

    /// The compatibility quad of the last snapshot's scene frame as (x, y, width, height).
    fn compat(&self) -> Option<[f64; 4]> {
        self.last().scene.and_then(|frame| {
            frame
                .compat()
                .map(|quad| [quad.x, quad.y, quad.width, quad.height])
        })
    }

    /// The scene frame's quads of the last snapshot as (x, y, width, height), in painter order.
    fn rects(&self) -> Vec<[f64; 4]> {
        self.last().scene.map_or_else(Vec::new, |frame| {
            frame
                .quads()
                .iter()
                .map(|quad| [quad.x, quad.y, quad.width, quad.height])
                .collect()
        })
    }

    fn tints(&self) -> Vec<[u8; 4]> {
        self.last().scene.map_or_else(Vec::new, |frame| {
            frame.quads().iter().map(|quad| quad.tint.rgba()).collect()
        })
    }
}

/// The backend a rig is composed for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A resource service in backend mode and the `[frame]` update control.
    Native,
    /// A headless service and no update source.
    Headless,
    /// A backend-mode service and the update control, composed for `glfw-vulkan` (the same as `Native` here: the extensions
    /// do not differ between the two windowed backends).
    Glfw,
    /// No service, as a test builds a run without one.
    NoService,
}

type Records = Arc<Mutex<Vec<(ck_log::Level, &'static str, String)>>>;

struct Rig {
    _dir: Dir,
    root: PathBuf,
    service: Option<ResourceService>,
    bridge: Arc<SceneBridge>,
    seen: Arc<Seen>,
    end: RenderEnd,
    extensions: Vec<Extension>,
    control: ck_window::UpdateControl,
    notes: Arc<HeadlessNotes>,
    records: Records,
}

fn wakes() -> ServiceWakes {
    ServiceWakes {
        jobs: None,
        uploads: None,
        retirements: None,
    }
}

impl Rig {
    fn new(kind: Kind) -> Self {
        Self::with(kind, false, ResourceLimits::DEFAULT)
    }

    fn with(kind: Kind, upgraded: bool, limits: ResourceLimits) -> Self {
        let dir = Dir::new();
        fs::write(dir.0.join("a.png"), png(8, 4, &[200; 8 * 4 * 4])).expect("an image");
        fs::write(dir.0.join("b.png"), png(4, 4, &[100; 4 * 4 * 4])).expect("an image");
        let root = dir.0.clone();
        let service = match kind {
            Kind::NoService => None,
            Kind::Native | Kind::Glfw | Kind::Headless => Some(
                ResourceService::with_assets(
                    limits,
                    if kind == Kind::Headless {
                        Mode::Headless
                    } else {
                        Mode::Backend
                    },
                    wakes(),
                    Some(Assets::new(root.clone())),
                )
                .expect("a service"),
            ),
        };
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
        let records: Records = Arc::new(Mutex::new(Vec::new()));
        let notes = {
            let kept = Arc::clone(&records);
            Arc::new(HeadlessNotes::with_sink(Box::new(
                move |level, category, text| {
                    kept.lock().unwrap_or_else(PoisonError::into_inner).push((
                        level,
                        category,
                        text.to_owned(),
                    ));
                },
            )))
        };
        let headless = (kind == Kind::Headless).then(|| Arc::clone(&notes));
        let (render, end) = render_api::extension_with_end(
            Some(root.clone()),
            writer,
            headless.clone(),
            service.clone(),
            upgraded,
        );
        let control = UpdateSettings::new(60, Duration::from_millis(100))
            .expect("valid pacing")
            .control();
        let frame = frame_api::extension(
            false,
            match kind {
                Kind::Native | Kind::Glfw => FrameBackend::Control(control.clone()),
                Kind::Headless | Kind::NoService => FrameBackend::Headless,
            },
            FrameRegistration::default(),
        );
        let window = window_api::extension(Requests::new().writer(Notifier::new()), headless, None);
        Self {
            _dir: dir,
            root,
            service: service.clone(),
            bridge,
            seen,
            end,
            extensions: vec![window, render, texture_api::extension(service), frame],
            control,
            notes,
            records,
        }
    }

    fn service(&self) -> &ResourceService {
        self.service.as_ref().expect("a service")
    }

    /// The error text of `call`, or `ok`, without the `runtime error: ` that Lua puts before a host function's message.
    fn error(&self, call: &str) -> String {
        let text = error_in_ui(&self.extensions, call);
        text.strip_prefix("runtime error: ")
            .map_or(text.clone(), str::to_owned)
    }

    fn run(&self, body: &str) -> Vec<Option<ConfigValue>> {
        run_in_ui(&self.extensions, body)
    }

    /// Runs the loaders: every queued job, to the end.
    fn run_jobs(&self) {
        while let Some(job) = self.service().take_job() {
            self.service().complete(job.run());
        }
    }

    /// Plays the backend: every revision waiting for upload is committed and adopted.
    fn adopt_all(&self) {
        let mut uploads = Vec::new();
        while self.service().take_uploads(&mut uploads, 16) > 0 {
            for upload in uploads.drain(..) {
                assert_eq!(
                    self.service().try_commit(upload.key, upload.revision),
                    CommitOutcome::Committed
                );
                self.service().adopted(upload.key, upload.revision);
            }
        }
    }

    /// The first string a script returned.
    fn token(&self, body: &str) -> String {
        match self.run(body).into_iter().next() {
            Some(Some(ConfigValue::String(text))) => text,
            other => panic!("not a token: {other:?}"),
        }
    }

    /// A VM named `ui` over the rig's extensions with the completion hook, started, whose script is `script`.
    fn vm(&self, script: &str) -> (VmOwner, Dir) {
        self.vm_with(script, Vec::new())
    }

    /// [`vm`](Self::vm) with more extensions (a test's own host functions).
    fn vm_with(&self, script: &str, extra: Vec<Extension>) -> (VmOwner, Dir) {
        let dir = Dir::new();
        let entry = dir.0.join("main.lua");
        fs::write(&entry, script).expect("a script");
        let mut settings = VmSettings::new("ui", entry, ConfigValue::Table(BTreeMap::new()));
        settings.extensions.clone_from(&self.extensions);
        settings.extensions.extend(extra);
        settings.call_limit = 4;
        settings.on_complete = Some(self.end.completion_hook());
        let mut owner = VmOwner::spawn(settings).expect("the VM spawns");
        start_vm(&mut owner, VM_WAIT).expect("started");
        (owner, dir)
    }
}

/// Posts `callback` and waits for its outcome.
fn call(owner: &mut VmOwner, callback: &str) -> CallOutcome {
    owner.post(callback, Vec::new()).expect("posted");
    let give_up = Instant::now() + VM_WAIT;
    loop {
        if let Some(result) = owner.take_result() {
            return result.outcome;
        }
        assert!(Instant::now() < give_up, "the callback never answered");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn string(value: Option<&ConfigValue>) -> &str {
    match value {
        Some(ConfigValue::String(text)) => text,
        other => panic!("not a string: {other:?}"),
    }
}

fn integer(value: Option<&ConfigValue>) -> i64 {
    match value {
        Some(ConfigValue::Integer(number)) => *number,
        other => panic!("not an integer: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// frame
// ---------------------------------------------------------------------------------------------

fn enabled(control: &ck_window::UpdateControl) -> bool {
    format!("{control:?}").contains("enabled: true")
}

fn epoch(control: &ck_window::UpdateControl) -> u64 {
    let text = format!("{control:?}");
    let digits = text
        .split("epoch: ")
        .nth(1)
        .and_then(|rest| rest.split([',', ' ', '}']).next())
        .expect("an epoch");
    digits.parse().expect("a number")
}

mod frame_and_lifecycle;
mod groups_and_bounds;
mod ordering_and_locks;
mod textures_and_quads;
