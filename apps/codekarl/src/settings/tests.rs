//! Unit tests for settings persistence, UI host calls, bindings, and graphics controls.

use std::fs;
use std::sync::{Arc, Mutex, OnceLock};

use ck_lua::HostFunction;

use super::*;

mod bindings_and_capture;
mod graphics_and_display;
mod theme_and_debug;

struct LiveRig {
    _dir: crate::testing::Dir,
    config_path: PathBuf,
    settings_path: PathBuf,
    config: Config,
    requests: ck_window::Requests,
    notifier: Arc<ck_window::Notifier>,
    screen: crate::window_api::ScreenCell,
    bridge: Arc<ck_render_2d::SceneBridge>,
    headless: Option<Arc<crate::window_api::HeadlessNotes>>,
    update_control: ck_window::UpdateControl,
    relay: ck_render_2d::WakeRelay,
    runtime: Arc<Runtime>,
}

#[derive(Default)]
struct ScaleSink(Mutex<usize>);

impl ck_render_2d::QuadSink for ScaleSink {
    fn publish(&self, _snapshot: ck_render_2d::Snapshot) -> Option<ck_render_2d::Snapshot> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        None
    }
}

impl LiveRig {
    fn new(
        config_text: &str,
        screen_snapshot: Option<ck_window::ScreenSnapshot>,
        headless: bool,
    ) -> Self {
        Self::with_saved_settings(config_text, None, screen_snapshot, headless)
    }

    fn with_saved_settings(
        config_text: &str,
        saved_settings: Option<&str>,
        screen_snapshot: Option<ck_window::ScreenSnapshot>,
        headless: bool,
    ) -> Self {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, config_text).expect("write config");
        let initial_config = crate::config::load(&config_path).expect("load config");
        let settings_path = initial_config.settings_file.clone().expect("settings path");
        if let Some(saved_settings) = saved_settings {
            fs::write(&settings_path, saved_settings).expect("write saved settings");
        }
        let config = crate::config::load(&config_path).expect("load effective config");
        let settings_path = config.settings_file.clone().expect("settings path");
        let screen = Arc::new(OnceLock::new());
        if let Some(snapshot) = screen_snapshot {
            screen.set(snapshot).expect("set screen snapshot");
        }
        let requests = ck_window::Requests::new();
        let notifier = ck_window::Notifier::new();
        let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
        let headless = headless.then(|| Arc::new(crate::window_api::HeadlessNotes::logging()));
        let update_control = ck_window::UpdateControl::new();
        let request_writer = requests.writer(Arc::clone(&notifier));
        let resize = crate::window_api::ResizeSession::new(
            request_writer.clone(),
            Arc::clone(&screen),
            headless.clone(),
        );
        let relay = ck_render_2d::WakeRelay::default();
        relay.set_frame_limit(config.graphics.fps_limit);
        let runtime = Runtime::new_live(
            &config,
            None,
            request_writer,
            Arc::clone(&bridge),
            Some(update_control.clone()),
            resize,
            relay.clone(),
            PlaceNameSetting::new(config.graphics.place_names),
        )
        .expect("live settings runtime");
        Self {
            _dir: dir,
            config_path,
            settings_path,
            config,
            requests,
            notifier,
            screen,
            bridge,
            headless,
            update_control,
            relay,
            runtime,
        }
    }

    fn run(&self, script: &str) -> crate::testing::Harness {
        crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![self.runtime.extension()],
                requests: Some(self.requests.clone()),
                notifier: Some(Arc::clone(&self.notifier)),
                screen: Some(Arc::clone(&self.screen)),
                ui_scale_limit_k: self.config.ui_scale_limit_k,
                headless: self.headless.clone(),
                ..Default::default()
            },
        )
    }

    fn run_with_bridge(&self, script: &str) -> crate::testing::Harness {
        crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![self.runtime.extension()],
                requests: Some(self.requests.clone()),
                notifier: Some(Arc::clone(&self.notifier)),
                bridge: Some(Arc::clone(&self.bridge)),
                screen: Some(Arc::clone(&self.screen)),
                ui_scale_limit_k: self.config.ui_scale_limit_k,
                headless: self.headless.clone(),
                ..Default::default()
            },
        )
    }

    fn attach_scale_bridge(&self, pixels: (u32, u32)) -> Arc<ScaleSink> {
        self.bridge.set_ui_scale_limit(self.config.ui_scale_limit_k);
        let sink = Arc::new(ScaleSink::default());
        self.bridge
            .attach(
                &ck_window::WindowDesc {
                    title: "settings scale".into(),
                    width: pixels.0 / 2,
                    height: pixels.1 / 2,
                    clear: [0.0; 3],
                    unit: ck_window::SizeUnit::Points,
                    resizable: true,
                    min: None,
                    pixel_request: Some(ck_window::PixelRequest {
                        size: (1280, 800),
                        min: Some((1280, 800)),
                    }),
                },
                ck_window::PixelSize {
                    width: pixels.0,
                    height: pixels.1,
                },
                Arc::clone(&sink) as Arc<dyn ck_render_2d::QuadSink>,
            )
            .expect("attach settings scale bridge");
        sink
    }
}
