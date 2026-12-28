//! Lua callback argument encoding, update/pointer tables and answer mapping for the UI link.

use std::collections::BTreeMap;

use ck_lua::{CallOutcome, ConfigValue, VmError};
use ck_window::{Answer, CloseSource, Edge, UiEvent, UpdateEvent};

use crate::input_stash::InputStash;
use crate::window_api::{CLOSE_REQUEST, FRAME_UPDATE, OPENED};

/// The callback name and arguments of an event, for a window whose UI is in points.
///
/// # Errors
///
/// An update whose sequence is not a Lua integer (above `i64::MAX`): the call is not built, so no callback is ever given
/// an altered identity.
#[cfg(test)]
pub(super) fn call_of(
    event: &UiEvent,
    stash: &InputStash,
) -> Result<(&'static str, Vec<ConfigValue>), String> {
    call_in(event, stash, None)
}

/// [`call_of`] for a window whose UI is in UI units: an update carries `view`, the size in units, as its width and height.
pub(super) fn call_in(
    event: &UiEvent,
    stash: &InputStash,
    view: Option<(u32, u32)>,
) -> Result<(&'static str, Vec<ConfigValue>), String> {
    Ok(match event {
        UiEvent::Opened => (OPENED, Vec::new()),
        UiEvent::CloseRequested { source } => (
            CLOSE_REQUEST,
            vec![ConfigValue::String(
                match source {
                    CloseSource::Button => "button",
                    CloseSource::Key => "key",
                }
                .to_owned(),
            )],
        ),
        UiEvent::Update(update) => (FRAME_UPDATE, vec![update_table_in(update, stash, view)?]),
    })
}

/// A window size as the integer a script sees (a `u32` always fits, so the saturating end is unreachable).
pub(super) fn integer(value: impl TryInto<i64>) -> ConfigValue {
    ConfigValue::Integer(value.try_into().unwrap_or(i64::MAX))
}

pub(super) fn boolean(value: bool) -> ConfigValue {
    ConfigValue::Bool(value)
}

fn pointer_number(value: i32) -> ConfigValue {
    ConfigValue::Float(f64::from(value) / 256.0)
}

fn pointer_key(key: Option<&String>) -> ConfigValue {
    key.map_or(ConfigValue::Bool(false), |key| {
        ConfigValue::String(key.clone())
    })
}

pub(super) fn pointer_event_table(event: &crate::input_stash::PointerViewEvent) -> ConfigValue {
    let mut table = BTreeMap::from([
        (
            "kind".to_owned(),
            ConfigValue::String(event.kind.to_owned()),
        ),
        ("x".to_owned(), pointer_number(event.position.x)),
        ("y".to_owned(), pointer_number(event.position.y)),
        ("key".to_owned(), pointer_key(event.key.as_ref())),
        ("inside".to_owned(), ConfigValue::Bool(event.inside)),
    ]);
    if let Some(amount) = event.amount {
        table.insert(
            "amount".to_owned(),
            ConfigValue::Float(f64::from(amount) / 256.0),
        );
    }
    if let Some(unit) = event.unit {
        table.insert("unit".to_owned(), ConfigValue::String(unit.to_owned()));
    }
    if let Some(button) = event.button {
        table.insert("button".to_owned(), ConfigValue::String(button.to_owned()));
    }
    if let Some(tag) = &event.tag {
        table.insert("tag".to_owned(), ConfigValue::String(tag.clone()));
    }
    ConfigValue::Table(table)
}

/// The table a `frame_update` callback is given (design §8.2): `dt`, `elapsed` (seconds), `sequence`; the window in
/// points (`width`, `height`) and in pixels (`pixel_width`, `pixel_height`); `actions`, one entry per action name of
/// the run's bindings, unbound ones included, each `{held, pressed, released}`; `transitions`, the ordered edges as
/// `{action = name, kind = "press" | "release"}`; and `overflow`, `reset`. The input fields come from the stash (what the input
/// ticks gathered since the last accepted post); the rest from the event. Built from `ConfigValue` only (no `mlua` type), in
/// O(actions + transitions), both bounded by the stash.
///
/// The sequence is a `u64` and a script's integer an `i64`; a sequence above `i64::MAX` is an error (never saturated or
/// wrapped), which the link turns into a terminal failure.
#[cfg(test)]
pub(super) fn update_table(
    update: &UpdateEvent,
    stash: &InputStash,
) -> Result<ConfigValue, String> {
    update_table_in(update, stash, None)
}

/// [`update_table`] with `view`, when the window's UI is in UI units, as `width` and `height`: the size the UI lays out in. The pixel
/// size is always the drawable's.
pub(super) fn update_table_in(
    update: &UpdateEvent,
    stash: &InputStash,
    view: Option<(u32, u32)>,
) -> Result<ConfigValue, String> {
    let (width, height) = view.unwrap_or(update.metrics.points);
    let sequence = i64::try_from(update.sequence).map_err(|_| {
        format!(
            "frame_update sequence {} does not fit a Lua integer (at most {})",
            update.sequence,
            i64::MAX
        )
    })?;
    let actions = stash
        .actions()
        .map(|(name, action)| {
            (
                name.to_owned(),
                ConfigValue::Table(BTreeMap::from([
                    ("held".to_owned(), boolean(action.held)),
                    ("pressed".to_owned(), boolean(action.pressed)),
                    ("released".to_owned(), boolean(action.released)),
                ])),
            )
        })
        .collect();
    let transitions = stash
        .transitions()
        .map(|transition| {
            ConfigValue::Table(BTreeMap::from([
                (
                    "action".to_owned(),
                    ConfigValue::String(transition.action.clone()),
                ),
                (
                    "kind".to_owned(),
                    ConfigValue::String(
                        match transition.edge {
                            Edge::Press => "press",
                            Edge::Release => "release",
                        }
                        .to_owned(),
                    ),
                ),
            ]))
        })
        .collect();
    let mut fields = BTreeMap::from([
        ("dt".to_owned(), ConfigValue::Float(update.dt.as_secs_f64())),
        (
            "elapsed".to_owned(),
            ConfigValue::Float(update.elapsed.as_secs_f64()),
        ),
        ("sequence".to_owned(), ConfigValue::Integer(sequence)),
        ("width".to_owned(), integer(width)),
        ("height".to_owned(), integer(height)),
        (
            "pixel_width".to_owned(),
            integer(update.metrics.pixels.width),
        ),
        (
            "pixel_height".to_owned(),
            integer(update.metrics.pixels.height),
        ),
        ("actions".to_owned(), ConfigValue::Table(actions)),
        ("transitions".to_owned(), ConfigValue::Array(transitions)),
        ("overflow".to_owned(), boolean(stash.overflow())),
        ("reset".to_owned(), boolean(stash.reset())),
        // The typed entries (CK-314), one ordered list: `{kind = "char", text = "á"}` for a committed character, and `{kind = name}` for
        // an edit command (`"backspace"`, `"enter"`, `"tab"`, `"backtab"`, `"left"`, `"right"`, `"up"`, `"down"`). `typed_lost` says that entries were dropped at the
        // bound; `typed_epoch` is the generation of the latest `window.set_text_input` call the main thread has applied.
        (
            "typed".to_owned(),
            ConfigValue::Array(stash.typed().copied().map(typed_entry_table).collect()),
        ),
        ("typed_lost".to_owned(), boolean(stash.typed_lost())),
        (
            "typed_epoch".to_owned(),
            ConfigValue::Integer(i64::try_from(stash.typed_epoch()).unwrap_or(i64::MAX)),
        ),
    ]);
    if let Some(capture) = stash.capture() {
        fields.insert("capture".to_owned(), capture_table(capture));
    }
    if let Some(pointer) = stash.pointer() {
        fields.insert(
            "pointer".to_owned(),
            ConfigValue::Table(BTreeMap::from([
                ("x".to_owned(), pointer_number(pointer.position.x)),
                ("y".to_owned(), pointer_number(pointer.position.y)),
                ("held".to_owned(), boolean(pointer.held)),
                ("over".to_owned(), pointer_key(pointer.over.as_ref())),
                ("overflow".to_owned(), boolean(stash.pointer_overflow())),
                (
                    "events".to_owned(),
                    ConfigValue::Array(stash.pointer_events().map(pointer_event_table).collect()),
                ),
            ])),
        );
    }
    Ok(ConfigValue::Table(fields))
}

pub(super) fn capture_table(capture: &ck_window::CaptureResult) -> ConfigValue {
    let (kind, value) = match &capture.outcome {
        ck_window::CaptureOutcome::Binding(binding) => {
            ("binding", ConfigValue::String(binding.clone()))
        }
        ck_window::CaptureOutcome::Cancelled(reason) => (
            "cancelled",
            ConfigValue::String(
                match reason {
                    ck_window::CaptureCancelReason::Replaced => "replaced",
                    ck_window::CaptureCancelReason::Requested => "requested",
                    ck_window::CaptureCancelReason::Focus => "focus",
                }
                .to_owned(),
            ),
        ),
    };
    ConfigValue::Table(BTreeMap::from([
        ("id".to_owned(), ConfigValue::String(capture.id.clone())),
        ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
        ("value".to_owned(), value),
    ]))
}

/// One typed entry as the update's table.
pub(super) fn typed_entry_table(entry: ck_window::TypedEntry) -> ConfigValue {
    use ck_window::TypedEntry;
    let (kind, text) = match entry {
        TypedEntry::Char(character) => ("char", Some(character.to_string())),
        TypedEntry::Backspace => ("backspace", None),
        TypedEntry::Enter => ("enter", None),
        TypedEntry::Tab => ("tab", None),
        TypedEntry::Backtab => ("backtab", None),
        TypedEntry::Left => ("left", None),
        TypedEntry::Right => ("right", None),
        TypedEntry::Up => ("up", None),
        TypedEntry::Down => ("down", None),
        TypedEntry::Delete => ("delete", None),
    };
    let mut fields = BTreeMap::from([("kind".to_owned(), ConfigValue::String(kind.to_owned()))]);
    if let Some(text) = text {
        fields.insert("text".to_owned(), ConfigValue::String(text));
    }
    ConfigValue::Table(fields)
}

/// The name of an event's callback.
pub(super) fn name_of(event: &UiEvent) -> &'static str {
    match event {
        UiEvent::Opened => OPENED,
        UiEvent::CloseRequested { .. } => CLOSE_REQUEST,
        UiEvent::Update(_) => FRAME_UPDATE,
    }
}

/// The answer a call's outcome gives.
pub(crate) fn answer_of(event: &UiEvent, outcome: CallOutcome) -> Answer {
    match outcome {
        // An update's results are ignored: any return completes it.
        CallOutcome::Returned(_) if matches!(event, UiEvent::Update(_)) => Answer::Returned,
        CallOutcome::Returned(values) => {
            if matches!(values.first(), Some(Some(ConfigValue::Bool(true)))) {
                Answer::Accept
            } else {
                Answer::Decline
            }
        }
        CallOutcome::NotRegistered => Answer::NotRegistered,
        CallOutcome::Failed { message, traceback } => Answer::Failed {
            message: format!(
                "ui callback {} failed: {message}\n{traceback}",
                name_of(event)
            ),
        },
    }
}

/// The text of a terminal failure of the UI VM.
pub(super) fn describe(error: VmError) -> String {
    match crate::vm::owner_error(error) {
        ck_runtime::OwnerError::Failed { message } => message,
        ck_runtime::OwnerError::Deadline => "deadline missed".to_owned(),
    }
}
