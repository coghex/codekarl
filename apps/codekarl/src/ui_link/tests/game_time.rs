//! Tests for `game.on_time` delivery, view-revision retention, re-arming drain and anti-starvation.

use super::*;

/// A UI VM running `script` with `game.on_time` and a `window.record` that notes `hour speed paused`, over a link with a
/// simulation slot the test publishes to.
pub(super) struct Timed {
    pub(super) harness: Harness,
    pub(super) link: CodekarlUi,
    pub(super) slot: Arc<SimSlot>,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
}

pub(super) fn timed(script: &str, extras: Extras) -> Timed {
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let text: Vec<String> = arguments
                .iter()
                .flatten()
                .map(|value| match value {
                    ConfigValue::Integer(number) => number.to_string(),
                    ConfigValue::String(text) => text.clone(),
                    ConfigValue::Bool(flag) => flag.to_string(),
                    other => format!("{other:?}"),
                })
                .collect();
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(text.join(" "));
            Ok(Vec::new())
        })
    };
    let registered = Arc::new(AtomicBool::new(false));
    let views = Arc::new(game_api::ViewCache::default());
    let mut extras = extras;
    extras.functions.push(("record", record));
    extras.extensions.push(
        game_api::extension(
            Arc::clone(&registered),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
            crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
        )
        .function("culture", game_api::culture_function(Arc::clone(&views)))
        .function(
            "place",
            game_api::place_function(
                Arc::clone(&views),
                vec![],
                crate::place_names::PlaceNameSetting::default(),
            ),
        )
        .function(
            "events",
            game_api::events_function(
                Arc::clone(&views),
                vec![],
                crate::place_names::PlaceNameSetting::default(),
            ),
        ),
    );
    let harness = Harness::new(script, extras);
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let link = harness.ui.clone().with_sim(SimLink {
        views,
        controls: crate::game::controls::SimControls::new(sender),
        slot: Arc::clone(&slot),
        time_registered: registered,
        hover_registered: Arc::new(AtomicBool::new(false)),
        select_registered: Arc::new(AtomicBool::new(false)),
    });
    Timed {
        harness,
        link,
        slot,
        seen,
    }
}

impl Timed {
    pub(super) fn seen(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Runs the link's passes until `count` `game_time` calls have run, at most ten seconds.
    pub(super) fn pump_until(&mut self, count: usize) {
        let give_up = Instant::now() + Duration::from_secs(10);
        while self.seen().len() < count {
            let _ = self.link.take_answer();
            assert!(
                Instant::now() < give_up,
                "{} calls, not {count}",
                self.seen().len()
            );
            thread::yield_now();
        }
        // The last call's result is taken too.
        while self.link.outstanding() > 0 {
            let _ = self.link.take_answer();
            assert!(Instant::now() < give_up, "a call is still outstanding");
            thread::yield_now();
        }
    }
}

const ON_TIME: &str =
    "game.on_time(function(t) window.record(t.hour, t.speed, tostring(t.paused)) end)";

/// A snapshot that carries the economy view `view` under `revision`.
pub(super) fn snapshot_with_view(
    hour: u8,
    revision: u64,
    view: Arc<crate::game::view::EconomyView>,
) -> SimSnapshot {
    let mut snapshot = snapshot_at(hour, 1, None);
    snapshot.economy_revision = revision;
    snapshot.economy = Some(view);
    snapshot
}

/// A view of one place, `fixture`, with `workers` people working.
fn fixture_view(workers: u64) -> Arc<crate::game::view::EconomyView> {
    Arc::new(crate::game::view::EconomyView {
        places: vec![crate::game::view::PlaceView {
            id: "fixture".to_owned(),
            workers,
            ..crate::game::view::PlaceView::default()
        }],
        ..crate::game::view::EconomyView::default()
    })
}

/// The UI script of the view tests. Each `game_time` call reads the view of its own revision, and of the revision the call before
/// it carried (pending and pinned, or the last completed: served either way). An `Opened` event reads the newest revision the
/// script has seen, and then runs `probe` (Lua that may call `window.record`).
fn reads_views(probe: &str) -> String {
    format!(
        r"
    latest = 0
    local function refusal(revision)
      local ok, err = pcall(game.place, 'fixture', revision)
      if ok then return 'served' end
      return tostring(err):match('game%.place: [^\n]*')
    end
    game.on_time(function(t)
      local previous = latest
      latest = t.economy_revision
      window.hold()
      local own = tostring(game.place('fixture', t.economy_revision).workers)
      local before = 'none'
      if previous ~= 0 then before = tostring(game.place('fixture', previous).workers) end
      window.record('time', tostring(t.economy_revision), own, before)
    end)
    window.on_opened(function()
      window.record('opened', tostring(latest), tostring(game.place('fixture', latest).workers))
      {probe}
    end)
"
    )
}

mod delivery_and_revisions;
mod saturation_and_fairness;
