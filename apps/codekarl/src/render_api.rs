//! The `render` extension of the UI VM (design §5, §8.2): the Lua surface of the scene bridge.
//!
//! [`extension`] builds the `ck-lua` [`Extension`] the VM named `ui` gets, next to `window`, `texture` and `frame`; no other
//! VM does. Its host functions run on the UI VM's owner thread:
//!
//! - `render.quad{image=, x=, y=, width=, height=}` opens and decodes the named image from the assets directory
//!   ([`Assets`]: a relative name, beneath the root, the root resolved at the first call), builds a [`ck_render_2d::Quad`]
//!   (`x` and `y` default to 0, `width` and `height` to the image's size in points) and writes it through the
//!   run's one [`SceneWriter`]. Every error is an ordinary Lua error naming the file and the reason, and **a
//!   failed call changes nothing**: the image is opened and the quad built and checked before the writer is
//!   touched;
//! - `render.clear_quad()` clears the quad. On the **upgraded** backend (the flag the composition sets: both windowed
//!   backends) both legacy calls go through [`LegacyLane`], with its errors prefixed `render.quad:`; on headless runs they keep
//!   exactly the path above;
//! - the group calls of milestone 8, slice 4 (`docs/ui-design.md` §3.4): `render.create_group()` → a group token,
//!   `render.create_quad{..., group=}`, `render.raise_group(g)`, `render.lower_group(g)`, `render.raise_groups{g1, ..., gn}`,
//!   `render.set_group_visible(g, bool)`, `render.set_group_offset(g, x, y)`, `render.set_group_clip(g, {x, y, width, height} | nil)`,
//!   `render.destroy_group(g)`, `render.set_hit(key, rects | nil, g?)` and `render.set_hit_tag(key, tag | nil)` (CK-381: a label published with the key's regions and copied into the button events routed to them). Each validates before it changes anything;
//! - the scene API of the design (§8.2): `render.create_quad{texture=, x=, y=, width=, height=}` → a quad token,
//!   `render.set_position(quad, x, y)`, `render.set_rect(quad, x, y, width, height)` and `render.destroy_quad(quad)`. Each
//!   validates every argument before it changes anything, and reports a refusal as an ordinary Lua error starting with the
//!   function's name. They edit the writer's scene; the frame is published by the UI VM's completion hook
//!   ([`RenderEnd::completion_hook`]) after startup and after every posted callback, at most one frame each, so no call
//!   copies the scene.
//!
//! The writer is `Send` but not `Sync`, while host functions must be `Send + Sync`, so it sits in a
//! `Mutex<Option<SceneWriter>>`. The lock is **owner-only and uncontended**: during the run only the UI VM's owner thread
//! takes it (host calls and the completion hook run there, one at a time) and the composition takes it once, after that
//! thread has finished, for [`RenderEnd::end`], which moves the writer out and drops it. It is never held across a call into
//! Lua, an upload, a wait or I/O, and no other thread takes it.
//!
//! **After the run's end.** The new scene calls validate their cheap arguments and then raise the service's `Ended` error,
//! and retain nothing (no edit, no `TextureRef`, no publication): once the resource service was closed (admission closes
//! before the VMs' `shutdown()`), and once the writer's `end()` emptied the slot. Detaching the scene bridge alone is not
//! the end of a scene call: while the service remains open and the writer slot remains present, group and hit edits are
//! accepted into the writer and their publication is discarded by the detached bridge, as for quad edits. The check reads
//! the service's closed state first; a close that lands just after it is caught by the writer's slot at the latest (the next
//! call, or `end`, reports `Ended`). Only the legacy calls keep M4's semantics after the end: discarded and counted.
//!
//! **A run without a resource service** (only a test builds one; every real run has a service) raises "`<function>`: this run
//! has no resource service" from each new call, after the same argument validation.
//!
//! **Headless runs** get the same extension: every call is validated exactly as in a windowed run and the result is
//! applied to the editable scene, whose publications the bridge stores and nothing draws. The first accepted scene call
//! logs one `info render: scene calls ignored: headless run` record and every later one is counted ([`HeadlessNotes`]) in
//! the run's one `debug` record with the window calls. The scene writer is used in both kinds of run, so that once the
//! application ends the bridge, a late write (the UI VM's `shutdown()`, a decode still running) is discarded and counted the
//! same way.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ck_lua::{Completion, ConfigValue, Extension, HostFunction};
use ck_render_2d::{Assets, GroupKey, LegacyError, LegacyLane, QuadKey, SceneWriter, Tint};
use ck_resources::{AdmitError, ResourceService};

use crate::texture_api::no_service;
use crate::window_api::{HeadlessNotes, number};

mod groups;
mod quads;
#[cfg(test)]
mod tests;

/// What the host functions share.
struct Shared {
    /// The assets rule over the configured directory; `None` without a configuration file.
    assets: Option<Assets>,
    /// The run's one scene writer.
    writer: Mutex<Option<SceneWriter>>,
    /// The headless notes (a headless run).
    headless: Option<Arc<HeadlessNotes>>,
    /// The run's resource service; `None` only in a test that builds the extension without one.
    service: Option<ResourceService>,
    /// The legacy lane over the service and the assets root; `None` without a service.
    lane: Option<LegacyLane>,
    /// Whether the legacy calls go through the lane (the upgraded backend).
    upgraded: bool,
    /// Runs after the image is decoded and the quad built, before the scene is written: a test holds a decode
    /// "in flight" here.
    #[cfg(test)]
    after_decode: Option<Box<dyn Fn() + Send + Sync>>,
    /// The threads that took the writer's lock (a test counts them per thread).
    #[cfg(test)]
    lock_threads: Mutex<Vec<std::thread::ThreadId>>,
    /// Called by the upgraded `render.quad` right before and right after the lane's admission (the synchronous read and
    /// decode), with the writer's lock free: a test looks at the lock there.
    #[cfg(test)]
    lane_seam: Mutex<Option<LaneSeam>>,
}

/// A test's look at the upgraded `render.quad`, called with the name of the point it is at.
#[cfg(test)]
type LaneSeam = Arc<dyn Fn(&'static str) + Send + Sync>;

/// The keys `render.quad` takes.
const FIELDS: [&str; 5] = ["image", "x", "y", "width", "height"];
/// The keys `render.create_quad` takes.
const QUAD_FIELDS: [&str; 7] = ["texture", "x", "y", "width", "height", "group", "tint"];

/// A number field: absent (`None`), or a number; anything else is an error naming the field.
fn field(
    function: &str,
    table: &BTreeMap<String, ConfigValue>,
    name: &str,
) -> Result<Option<f64>, String> {
    match table.get(name) {
        None => Ok(None),
        Some(value) => number(value)
            .map(Some)
            .ok_or_else(|| format!("{function}: `{name}` must be a number")),
    }
}

/// Parses the public straight-alpha hex color and converts it to the renderer's premultiplied RGBA8 form.
pub(crate) fn parse_tint(function: &str, name: &str, value: &str) -> Result<Tint, String> {
    let invalid = || format!("{function}: `{name}` must be #rrggbb or #rrggbbaa");
    let digits = value.strip_prefix('#').ok_or_else(invalid)?;
    if digits.len() != 6 && digits.len() != 8 {
        return Err(invalid());
    }
    let bytes = digits.as_bytes();
    let nibble = |value: u8| match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    };
    let byte = |offset: usize| -> Result<u8, String> {
        let high = nibble(bytes[offset]).ok_or_else(invalid)?;
        let low = nibble(bytes[offset + 1]).ok_or_else(invalid)?;
        Ok((high << 4) | low)
    };
    let r = byte(0)?;
    let g = byte(2)?;
    let b = byte(4)?;
    let a = if digits.len() == 8 { byte(6)? } else { 255 };
    Ok(Tint::from_straight(r, g, b, a))
}

/// A number argument at `position` of `function`'s arguments.
fn number_argument(
    function: &str,
    arguments: &[Option<ConfigValue>],
    position: usize,
    name: &str,
) -> Result<f64, String> {
    arguments
        .get(position)
        .and_then(Option::as_ref)
        .and_then(number)
        .ok_or_else(|| format!("{function}: `{name}` must be a number"))
}

/// A quad token argument (the first one): a string, parsed strictly.
fn quad_argument(function: &str, arguments: &[Option<ConfigValue>]) -> Result<QuadKey, String> {
    let Some(Some(ConfigValue::String(text))) = arguments.first() else {
        return Err(format!(
            "{function}: expected a quad token as the first argument"
        ));
    };
    QuadKey::from_token(text).map_err(|error| format!("{function}: {error}"))
}

/// A group token argument at `position` of `function`'s arguments: a string, parsed strictly.
fn group_argument(
    function: &str,
    arguments: &[Option<ConfigValue>],
    position: usize,
) -> Result<GroupKey, String> {
    let Some(Some(ConfigValue::String(text))) = arguments.get(position) else {
        return Err(format!(
            "{function}: expected a group token as argument {}",
            position + 1
        ));
    };
    group_from(function, text)
}

/// A group token, parsed strictly.
fn group_from(function: &str, text: &str) -> Result<GroupKey, String> {
    GroupKey::from_token(text).map_err(|error| format!("{function}: {error}"))
}

/// The exact number of arguments, or the error.
fn arity(
    function: &str,
    arguments: &[Option<ConfigValue>],
    wanted: usize,
    usage: &str,
) -> Result<(), String> {
    if arguments.len() == wanted {
        Ok(())
    } else {
        Err(format!("{function}: expected {usage}"))
    }
}

impl Shared {
    /// The writer's lock. A test counts the threads that take it.
    fn writer(&self) -> MutexGuard<'_, Option<SceneWriter>> {
        #[cfg(test)]
        self.lock_threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(std::thread::current().id());
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note_accepted(&self) {
        if let Some(notes) = &self.headless {
            notes.accepted_render();
        }
    }

    /// The service of a new scene call, after its arguments were checked: a test's run may have none, and after the run's end
    /// the service is closed. Nothing is retained or edited on either refusal.
    fn scene_service(&self, function: &str) -> Result<&ResourceService, String> {
        let Some(service) = &self.service else {
            return Err(no_service(function));
        };
        if service.is_closed() {
            return Err(format!("{function}: {}", AdmitError::Ended));
        }
        Ok(service)
    }

    /// Group and hit edits do not require a resource service in test-only runs, but when a run has one its closed state
    /// is the same scene-call end used by the quad calls. Bridge detachment is deliberately not an end.
    fn check_service_open(&self, function: &str) -> Result<(), String> {
        if self
            .service
            .as_ref()
            .is_some_and(ResourceService::is_closed)
        {
            return Err(format!("{function}: {}", AdmitError::Ended));
        }
        Ok(())
    }
}

/// The text of a legacy-lane refusal: the old wording with the `render.quad:` prefix.
fn legacy_message(error: &LegacyError, name: &str) -> String {
    match error {
        LegacyError::Geometry(error) => format!("render.quad: {name}: {error}"),
        other => format!("render.quad: {other}"),
    }
}

/// The `render` extension. `assets` is the configured assets directory (`None` without a configuration
/// file), `writer` the run's scene writer and `headless` the notes of a headless run. It has no resource
/// service: the new scene calls say so and the legacy calls keep their old path.
#[cfg(test)]
pub(crate) fn extension(
    assets: Option<PathBuf>,
    writer: SceneWriter,
    headless: Option<Arc<HeadlessNotes>>,
) -> Extension {
    extension_with_end(assets, writer, headless, None, false).0
}

/// An explicit end for the shared writer, which may otherwise be kept alive by the runtime's
/// parent wiring and owner spawn closures after the VM threads have stopped.
#[derive(Clone)]
pub(crate) struct RenderEnd(Arc<Shared>);

impl RenderEnd {
    /// Ends the writer: it is moved out of its slot and dropped, so every later scene call raises `Ended` and holds
    /// nothing. Taken once, by the composition, after the UI VM's thread has finished.
    pub(crate) fn end(&self) {
        let writer = self.0.writer().take();
        drop(writer);
    }

    /// The completion hook of the UI VM (design §8.1): after `startup()` and after every posted callback that has a result,
    /// on the owner thread, it publishes the scene (a frame only when something changed; none after the writer ended).
    pub(crate) fn completion_hook(&self) -> Arc<dyn Fn(Completion) + Send + Sync> {
        let shared = Arc::clone(&self.0);
        Arc::new(move |_| {
            if let Some(writer) = shared.writer().as_mut() {
                writer.publish();
            }
        })
    }

    #[cfg(test)]
    pub(crate) fn add_test_quad(
        &self,
        texture: ck_resources::TextureRef<ck_resources::ResourceState>,
    ) {
        let mut writer = self.0.writer();
        writer
            .as_mut()
            .expect("test scene writer is still active")
            .create_quad(texture, 0.0, 0.0, 1.0, 1.0)
            .expect("test quad fits the configured scene");
    }

    /// Installs the seam of the upgraded `render.quad` (see `Shared::lane_seam`).
    #[cfg(test)]
    pub(crate) fn set_lane_seam(&self, seam: LaneSeam) {
        *self
            .0
            .lane_seam
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(seam);
    }

    /// Whether the writer's lock is free right now (a `try_lock` that lets go at once).
    #[cfg(test)]
    pub(crate) fn writer_lock_is_free(&self) -> bool {
        self.0.writer.try_lock().is_ok()
    }

    /// The threads that took the writer's lock so far, in order (a test counts them per thread).
    #[cfg(test)]
    pub(crate) fn lock_threads(&self) -> Vec<std::thread::ThreadId> {
        self.0
            .lock_threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The extension and its end. `service` is the run's resource service; `upgraded` says the
/// legacy calls go through the lane (the composition passes `true` for both windowed backends).
pub(crate) fn extension_with_end(
    assets: Option<PathBuf>,
    writer: SceneWriter,
    headless: Option<Arc<HeadlessNotes>>,
    service: Option<ResourceService>,
    upgraded: bool,
) -> (Extension, RenderEnd) {
    let shared = shared(assets, writer, headless, service, upgraded);
    (build(&shared), RenderEnd(shared))
}

fn shared(
    assets: Option<PathBuf>,
    writer: SceneWriter,
    headless: Option<Arc<HeadlessNotes>>,
    service: Option<ResourceService>,
    upgraded: bool,
) -> Arc<Shared> {
    let lane = service
        .clone()
        .map(|service| LegacyLane::new(service, assets.clone().map(Assets::new)));
    Arc::new(Shared {
        assets: assets.map(Assets::new),
        writer: Mutex::new(Some(writer)),
        headless,
        service,
        lane,
        upgraded,
        #[cfg(test)]
        after_decode: None,
        #[cfg(test)]
        lock_threads: Mutex::new(Vec::new()),
        #[cfg(test)]
        lane_seam: Mutex::new(None),
    })
}

/// [`extension`], with `hold` run between the decode and the write of every `render.quad`.
#[cfg(test)]
pub(crate) fn extension_holding(
    assets: Option<PathBuf>,
    writer: SceneWriter,
    hold: Box<dyn Fn() + Send + Sync>,
) -> Extension {
    build(&Arc::new(Shared {
        assets: assets.map(Assets::new),
        writer: Mutex::new(Some(writer)),
        headless: None,
        service: None,
        lane: None,
        upgraded: false,
        after_decode: Some(hold),
        lock_threads: Mutex::new(Vec::new()),
        lane_seam: Mutex::new(None),
    }))
}

/// A host function of this module: a method of [`Shared`].
type HostCall = fn(&Shared, &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String>;

fn host_calls(shared: &Arc<Shared>) -> Vec<(&'static str, HostFunction)> {
    let function = |call: HostCall| {
        let shared = Arc::clone(shared);
        let function: HostFunction = Arc::new(move |arguments| call(&shared, arguments));
        function
    };
    vec![
        ("quad", function(Shared::quad)),
        ("clear_quad", function(Shared::clear_quad)),
        ("create_quad", function(Shared::create_quad)),
        ("set_position", function(Shared::set_position)),
        ("set_tint", function(Shared::set_tint)),
        ("set_rect", function(Shared::set_rect)),
        ("destroy_quad", function(Shared::destroy_quad)),
        ("set_hit", function(Shared::set_hit)),
        ("set_hit_tag", function(Shared::set_hit_tag)),
        ("create_group", function(Shared::create_group)),
        ("raise_group", function(Shared::raise_group)),
        ("lower_group", function(Shared::lower_group)),
        ("raise_groups", function(Shared::raise_groups)),
        ("set_group_visible", function(Shared::set_group_visible)),
        ("set_group_offset", function(Shared::set_group_offset)),
        ("set_group_clip", function(Shared::set_group_clip)),
        ("destroy_group", function(Shared::destroy_group)),
    ]
}

fn build(shared: &Arc<Shared>) -> Extension {
    host_calls(shared)
        .into_iter()
        .fold(Extension::new("render"), |extension, (name, call)| {
            extension.function(name, call)
        })
}

/// The real render host calls for a recording test rig. The rig wraps these calls to preserve its aliases and observations;
/// validation and scene edits remain those of the production handlers.
#[cfg(test)]
pub(crate) fn test_calls(
    assets: Option<PathBuf>,
    writer: SceneWriter,
    headless: Option<Arc<HeadlessNotes>>,
    service: ResourceService,
) -> (Vec<(&'static str, HostFunction)>, RenderEnd) {
    let shared = shared(assets, writer, headless, Some(service), false);
    (host_calls(&shared), RenderEnd(shared))
}
