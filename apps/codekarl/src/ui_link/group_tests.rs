//! Scene groups through the real input path and the widget library (milestone 8, slice 4): routing against a group's offset, clip and
//! visibility, the `inside` each routed event carries, a button's click decided from it, the library's `group` option, and the
//! placement of a button's backgrounds at the edges of the point domain.
//!
//! A real UI VM runs the library over the real `render` API and a real scene bridge with a recording sink; ticks come from `ck-input`'s
//! `Mapper`. Nothing sleeps: every update, and every posted callback, is awaited.

use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use ck_input::{Bindings, Mapper};
use ck_lua::{ConfigValue, Extension, HostFunction};
use ck_render_2d::{FrameQuad, HitRect, Metrics, POINT_DOMAIN, QuadSink, Snapshot};
use ck_resources::{Assets, Mode, ResourceLimits, ResourceService, ServiceWakes};
use ck_window::{
    CloseSource, PixelSize, PointerEvent, PointerPosition, ScrollUnit, UiEvent, UpdateEvent,
    WindowDesc, WindowMetrics,
};

use super::input_tick_tests::{Tables, answer, field, update};
use super::widget_witness_tests::{points, run_tick};
use super::*;
use crate::game::controls::SimControls;
use crate::game::slot::{PauseReason, SimSlot, SimSnapshot};
use crate::testing::{Extras, Harness, frame_extension};
use crate::{font, ui_link::SimLink};

#[path = "../../tests/support/map_selection_body.rs"]
mod map_selection_fixture;

mod chrome_and_focus;
mod clipping_and_drag;
mod guarded_loads;
mod placement_and_scale;
mod real_ui_and_tooltips;

/// What the sink last saw, and how many snapshots it has seen.
#[derive(Default)]
pub(super) struct Last {
    last: Mutex<Option<Snapshot>>,
    published: std::sync::atomic::AtomicUsize,
}

impl QuadSink for Last {
    fn publish(&self, snapshot: Snapshot) -> Option<Snapshot> {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(snapshot);
        self.published
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        None
    }
}

impl Last {
    /// How many snapshots were published: a callback that makes no scene call publishes none.
    pub(super) fn count(&self) -> usize {
        self.published.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .expect("a published snapshot")
    }

    pub(super) fn quads(&self) -> Vec<FrameQuad> {
        self.snapshot().scene.expect("a frame").quads().to_vec()
    }
}

/// The script every rig runs after the test's own: it dispatches each update's pointer and records what the library did.
const PRELUDE: &str = r#"
local pointer = require("lib.pointer")
clicks = 0
function click() clicks = clicks + 1 end
"#;

const REPORT: &str = r#"
frame.on_update(function(f)
  local p = f.pointer
  local kinds = {}
  if p then
    for _, e in ipairs(p.events) do
      kinds[#kinds + 1] = e.kind .. ":" .. tostring(e.key) .. ":" .. tostring(e.inside)
    end
  end
  pointer.dispatch(p)
  window.record({
    clicks = clicks,
    events = table.concat(kinds, ","),
    pressed = a ~= nil and a.pressed or false,
    look = a ~= nil and a.look or "",
  })
end)
"#;

pub(crate) struct Rig {
    pub(super) harness: Harness,
    pub(crate) link: CodekarlUi,
    pub(super) map: crate::map_app::SharedController,
    select_registered: Arc<AtomicBool>,
    pub(super) mapper: Mapper,
    request_reader: Option<ck_window::RequestReader>,
    pub(super) sink: Arc<Last>,
    pub(super) tables: Tables,
    pub(super) map_pointer: PointerPosition,
    pub(super) simulation_slot: Arc<SimSlot>,
    /// The run's controls (a clone shares the key block) and the receiving end of the simulation's control channel.
    pub(super) controls: SimControls,
    pub(crate) control_receiver: mpsc::Receiver<crate::game::core::Message>,
    sequence: u64,
}

impl Rig {
    /// A UI VM whose script is the prelude, `script` and the reporting callback. The window is 400 by 320 points at 2 pixels per point.
    pub(super) fn new(script: &str) -> Self {
        Self::with_script(
            &format!("{PRELUDE}\n{script}\n{REPORT}"),
            false,
            Vec::new(),
            None,
            None,
            None,
        )
    }

    /// Runs a fixture's full script without replacing its own frame callback with the reporting callback.
    pub(crate) fn new_fixture_body(script: &str) -> Self {
        Self::with_script(script, false, Vec::new(), None, None, None)
    }

    /// Runs a fixture body with a replacement `settings` host table.
    pub(super) fn new_fixture_body_with_settings(script: &str, settings: Extension) -> Self {
        Self::with_script(script, false, Vec::new(), Some(settings), None, None)
    }

    /// Runs a fixture with the real settings runtime and a paired glossary.
    pub(super) fn new_fixture_body_with_glossary(
        script: &str,
        settings: Extension,
        glossary: Extension,
    ) -> Self {
        Self::with_script(
            script,
            false,
            Vec::new(),
            Some(settings),
            Some(glossary),
            None,
        )
    }

    /// Runs a fixture against the production settings runtime and its loop request slot.
    pub(super) fn new_fixture_body_with_requests(
        script: &str,
        settings: Extension,
        reader: ck_window::RequestReader,
    ) -> Self {
        Self::with_script(
            script,
            false,
            Vec::new(),
            Some(settings),
            None,
            Some(reader),
        )
    }

    /// Runs a fixture body with additional host functions, for tests that need the same serialized data as a production API.
    pub(super) fn new_fixture_body_with_functions(
        script: &str,
        functions: Vec<(&'static str, HostFunction)>,
    ) -> Self {
        Self::with_script(script, false, functions, None, None, None)
    }

    /// [`new_fixture_body`](Self::new_fixture_body) for a window opened in screen pixels: its UI is in UI units at the scale its drawable
    /// allows.
    pub(super) fn new_fixture_body_in_pixels(script: &str) -> Self {
        Self::with_script(script, true, Vec::new(), None, None, None)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the shared real-VM harness setup stays together for all widget and fixture bodies"
    )]
    fn with_script(
        script: &str,
        in_pixels: bool,
        mut extra_functions: Vec<(&'static str, HostFunction)>,
        settings_extension: Option<Extension>,
        glossary_extension: Option<Extension>,
        request_reader: Option<ck_window::RequestReader>,
    ) -> Self {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets")
            .canonicalize()
            .expect("the shipped assets");
        let service = ResourceService::with_assets(
            ResourceLimits::DEFAULT,
            Mode::Backend,
            ServiceWakes {
                jobs: None,
                uploads: None,
                retirements: None,
            },
            Some(Assets::new(assets.clone())),
        )
        .expect("a resource service");
        let tables: Tables = Arc::default();
        let time_registered = Arc::new(AtomicBool::new(false));
        let hover_registered = Arc::new(AtomicBool::new(false));
        let select_registered = Arc::new(AtomicBool::new(false));
        // One control channel and one key block for the `game` extension and the link, as in a run, so a test sees what the script
        // sent and the link sees the block the script turned on.
        let (control_sender, control_receiver) = mpsc::channel();
        let controls = SimControls::new(control_sender);
        let game = crate::game_api::extension_with_select(
            Arc::clone(&time_registered),
            Arc::clone(&hover_registered),
            Arc::clone(&select_registered),
            Arc::new(|| {}),
            controls.clone(),
        );
        let record: HostFunction = {
            let tables = Arc::clone(&tables);
            Arc::new(move |arguments| {
                if let Some(Some(value)) = arguments.first() {
                    tables
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(value.clone());
                }
                Ok(Vec::new())
            })
        };
        extra_functions.insert(0, ("record", record));
        let test_save: HostFunction = {
            let controls = controls.clone();
            Arc::new(move |arguments| {
                if !arguments.is_empty() {
                    return Err("send_save_for_test takes no arguments".to_owned());
                }
                let (reply, result) = mpsc::channel();
                controls.send_save_for_test(
                    crate::game::core::SaveCall::New("rig save".to_owned()),
                    reply,
                );
                drop(result);
                Ok(Vec::new())
            })
        };
        extra_functions.insert(0, ("send_save_for_test", test_save));
        let harness = Harness::new(
            script,
            Extras {
                functions: extra_functions,
                extensions: vec![
                    frame_extension(),
                    game,
                    font::extension(Arc::new(
                        font::load_all(&assets).expect("the shipped fonts"),
                    )),
                    crate::theme::extension(Arc::new(
                        crate::theme::load(&assets).expect("the shipped theme"),
                    )),
                    settings_extension
                        .unwrap_or_else(|| crate::config::TooltipsConfig::default().extension()),
                    glossary_extension.unwrap_or_else(|| {
                        crate::glossary::extension(
                            Arc::new(
                                crate::glossary::load(
                                    &assets,
                                    &font::load_all(&assets).expect("the shipped fonts"),
                                )
                                .expect("the shipped glossary"),
                            ),
                            || false,
                        )
                    }),
                ],
                assets: Some(assets),
                service: Some(service),
                modules: Some(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui"),
                ),
                ..Extras::default()
            },
        );
        let sink = Arc::new(Last::default());
        let attached: Arc<dyn QuadSink> = Arc::clone(&sink) as Arc<dyn QuadSink>;
        harness
            .bridge
            .attach(
                &WindowDesc {
                    title: "t".to_owned(),
                    width: 400,
                    height: 320,
                    clear: [0.0; 3],
                    pixel_request: in_pixels.then_some(ck_window::PixelRequest {
                        size: (1280, 800),
                        min: Some((1280, 800)),
                    }),
                    ..WindowDesc::default()
                },
                PixelSize {
                    width: 800,
                    height: 640,
                },
                attached,
            )
            .expect("attached");
        let mut controller = crate::map_app::tests::hover_controller();
        let map_pointer = crate::map_app::tests::hover_pointer(&mut controller);
        let map = crate::map_app::shared(controller);
        let simulation_slot = SimSlot::new(Arc::new(|| {}));
        let link = CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map))
            .with_scene_bridge(Arc::clone(&harness.bridge))
            .with_sim(SimLink {
                views: Arc::default(),
                controls: controls.clone(),
                slot: Arc::clone(&simulation_slot),
                time_registered,
                hover_registered,
                select_registered: Arc::clone(&select_registered),
            });
        Self {
            harness,
            link,
            map,
            select_registered,
            mapper: Mapper::new(Bindings::from_entries(Vec::new()).expect("default bindings")),
            request_reader,
            sink,
            tables,
            map_pointer,
            simulation_slot,
            controls,
            control_receiver,
            sequence: 0,
        }
    }

    /// One input tick with these pointer events.
    pub(super) fn feed(&mut self, events: &[PointerEvent]) {
        for event in events {
            self.mapper.pointer(*event);
        }
        run_tick(&mut self.mapper, &mut self.link);
    }

    /// Applies one settings request batch as the main loop does before the next input event.
    pub(super) fn apply_settings_requests(&mut self) -> ck_window::RequestChanges {
        let Some(reader) = &self.request_reader else {
            panic!("this fixture has no settings request reader");
        };
        let changes = reader.take();
        if let Some(bindings) = changes.bindings.clone() {
            self.mapper.replace_bindings(bindings);
        }
        if let Some(capture) = changes.capture.clone() {
            match capture {
                ck_window::CaptureRequest::Arm(id) => self.mapper.arm_capture(id),
                ck_window::CaptureRequest::Cancel => self.mapper.cancel_capture(),
            }
        }
        changes
    }

    /// Posts the next `frame_update`, waits for it, and returns what the script recorded for it.
    pub(super) fn deliver(&mut self) -> ConfigValue {
        self.sequence += 1;
        self.link
            .post(update(self.sequence))
            .expect("the update is accepted");
        assert_eq!(answer(&mut self.link).answer, Answer::Returned);
        self.tables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .cloned()
            .expect("the update recorded a summary")
    }

    /// Posts a frame update to the fixture's own callback and waits for its completion.
    pub(super) fn deliver_fixture_frame(&mut self) {
        self.sequence += 1;
        self.link
            .post(update(self.sequence))
            .expect("the fixture update is accepted");
        let answered = answer(&mut self.link).answer;
        assert_eq!(
            answered,
            Answer::Returned,
            "fixture frame callback: {answered:?}"
        );
    }

    pub(super) fn deliver_game_time(&mut self, snapshot: &SimSnapshot) {
        self.simulation_slot.publish(snapshot.clone());
        self.deliver_fixture_frame();
        // `take_answer` posts game_time after the frame_update; its answer can still be pending when that frame returns.
        // A following frame is queued behind game_time, so waiting for its answer makes this helper a completion barrier.
        self.deliver_fixture_frame();
    }

    /// Posts a fixture frame at an explicit window size and pixel scale.
    pub(super) fn deliver_fixture_frame_at(&mut self, width: u32, height: u32, scale: u32) {
        self.sequence += 1;
        self.link
            .post(UiEvent::Update(UpdateEvent {
                sequence: self.sequence,
                elapsed: std::time::Duration::from_millis(16),
                dt: std::time::Duration::from_millis(16),
                metrics: WindowMetrics {
                    points: (width, height),
                    pixels: PixelSize {
                        width: width * scale,
                        height: height * scale,
                    },
                },
            }))
            .expect("fixture update is accepted");
        let answered = answer(&mut self.link).answer;
        assert_eq!(
            answered,
            Answer::Returned,
            "fixture frame callback: {answered:?}"
        );
    }

    /// Runs the script's `window.on_opened` callback and waits (its edits are published by the completion hook).
    pub(crate) fn opened(&mut self) {
        self.link.post(UiEvent::Opened).expect("posted");
        let answered = answer(&mut self.link).answer;
        // Only a failure matters for `Opened`.
        assert!(
            !matches!(answered, Answer::Failed { .. }),
            "the opened callback failed: {answered:?}"
        );
    }

    /// Routes Escape through the app's real window close-request callback.
    pub(super) fn escape(&mut self) -> bool {
        self.link
            .post(UiEvent::CloseRequested {
                source: CloseSource::Key,
            })
            .expect("the Escape close request is accepted");
        matches!(answer(&mut self.link).answer, Answer::Decline)
    }

    /// The topmost published key at a point, if any.
    pub(super) fn key_at(&self, x: f64, y: f64) -> Option<String> {
        self.harness
            .bridge
            .hit_regions()
            .expect("published regions")
            .key_at(points(x, y))
            .map(str::to_owned)
    }
}

fn clicks(summary: &ConfigValue) -> i64 {
    match field(summary, "clicks") {
        ConfigValue::Integer(count) => *count,
        other => panic!("clicks: an integer, got {other:?}"),
    }
}

fn text(summary: &ConfigValue, name: &str) -> String {
    match field(summary, name) {
        ConfigValue::String(text) => text.clone(),
        other => panic!("{name}: a string, got {other:?}"),
    }
}

fn pressed(summary: &ConfigValue) -> bool {
    matches!(field(summary, "pressed"), ConfigValue::Bool(true))
}

fn down(x: f64, y: f64) -> PointerEvent {
    PointerEvent::Down(points(x, y))
}

fn up(x: f64, y: f64) -> PointerEvent {
    PointerEvent::Up(points(x, y))
}

#[test]
fn both_backend_map_selection_bodies_start_and_receive_pointer_events_in_a_real_ui_vm() {
    const CHILD: &str = "CK_UI_LINK_MAP_SELECT_VM_CHILD";
    const WINDOWED: &str = "CK_WINDOWED_TEST_MAP_SELECT";
    const VULKAN: &str = "CK_VULKAN_TEST_MAP_SELECT";
    const TEST_NAME: &str = "ui_link::group_tests::both_backend_map_selection_bodies_start_and_receive_pointer_events_in_a_real_ui_vm";

    if std::env::var_os(CHILD).is_none() {
        real_ui_and_tooltips::assert_both_backend_fixture_vms(CHILD, WINDOWED, VULKAN, TEST_NAME);
        return;
    }

    let markers = std::env::var_os(WINDOWED)
        .or_else(|| std::env::var_os(VULKAN))
        .map(std::path::PathBuf::from)
        .expect("the child has a backend worker marker directory");
    real_ui_and_tooltips::run_map_selection_fixture_vm(&markers);
}

/// A button "Go" at local (10, 10) in a group offset by (100, 50): its published rectangle is x 110..142, y 60..90.
const OFFSET_BUTTON: &str = r#"
local button = require("lib.button")
g = render.create_group()
render.set_group_offset(g, 100, 50)
a = button.new{x = 10, y = 10, text = "Go", on_click = click, group = g}
window.on_opened(function() end)
"#;

fn pointer_inside_hit_key(rig: &Rig, key: &str) -> PointerPosition {
    let hits = rig
        .harness
        .bridge
        .hit_regions()
        .expect("published hit regions");
    for y in (0..320 * 256).step_by(256) {
        for x in (0..400 * 256).step_by(256) {
            let point = PointerPosition { x, y };
            if hits
                .regions()
                .iter()
                .any(|region| region.key() == key && region.rect().contains(point))
            {
                return point;
            }
        }
    }
    panic!("hit key {key} has no point in the fixture window");
}
