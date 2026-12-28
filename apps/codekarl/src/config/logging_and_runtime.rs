//! Logging, runtime deadline, window and input-binding TOML schema types.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::time::Duration;

use ck_log::{ColourMode, Filter, Level, Settings};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer};

use super::table_only;
use crate::mode::Backend;

/// A log level named in the file.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
struct LevelName(Level);

impl TryFrom<String> for LevelName {
    type Error = ck_log::ParseLevelError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse().map(Self)
    }
}

/// A colour mode named in the file.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
struct ColourName(ColourMode);

/// The text is not a colour mode.
#[derive(Debug)]
struct UnknownColour(String);

impl fmt::Display for UnknownColour {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unknown colour {:?}: expected auto, always or never",
            self.0
        )
    }
}

impl TryFrom<String> for ColourName {
    type Error = UnknownColour;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match text.as_str() {
            "auto" => Ok(Self(ColourMode::Auto)),
            "always" => Ok(Self(ColourMode::Always)),
            "never" => Ok(Self(ColourMode::Never)),
            _ => Err(UnknownColour(text)),
        }
    }
}

/// A category named as a key of `[log.categories]`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
struct CategoryName(String);

impl TryFrom<String> for CategoryName {
    type Error = ck_log::InvalidCategory;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        // `Filter` decides what a valid category is, and names the offending text in its error.
        Filter::new(Level::Info).set_category(&text, Level::Info)?;
        Ok(Self(text))
    }
}

/// The keys of the `log` table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Fields {
    level: LevelName,
    timestamps: bool,
    colour: ColourName,
    categories: BTreeMap<CategoryName, LevelName>,
}

impl Default for Fields {
    fn default() -> Self {
        Self {
            level: LevelName(Level::Info),
            timestamps: true,
            colour: ColourName(ColourMode::Auto),
            categories: BTreeMap::new(),
        }
    }
}

/// The `log` table.
#[derive(Debug, Default)]
pub(super) struct Log(pub(super) Fields);

impl<'de> Deserialize<'de> for Log {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `log`").map(Log)
    }
}

/// What the file says about logging, with the defaults filled in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LogConfig {
    pub(crate) level: Level,
    pub(crate) timestamps: bool,
    pub(crate) colour: ColourMode,
    /// Per-category levels, in name order.
    pub(crate) categories: Vec<(String, Level)>,
}

impl Default for LogConfig {
    fn default() -> Self {
        Log::default().into()
    }
}

impl From<Log> for LogConfig {
    fn from(Log(fields): Log) -> Self {
        Self {
            level: fields.level.0,
            timestamps: fields.timestamps,
            colour: fields.colour.0,
            categories: fields
                .categories
                .into_iter()
                .map(|(name, level)| (name.0, level.0))
                .collect(),
        }
    }
}

impl LogConfig {
    /// The `ck_log` settings this configuration asks for. `is_terminal` and `no_color` (the value of
    /// `NO_COLOR`, `None` when unset) only matter for `colour = "auto"`.
    pub(crate) fn settings(
        &self,
        is_terminal: bool,
        no_color: Option<&OsStr>,
    ) -> Result<Settings, String> {
        let mut filter = Filter::new(self.level);
        for (category, level) in &self.categories {
            filter
                .set_category(category, *level)
                .map_err(|error| error.to_string())?;
        }
        Ok(Settings {
            filter,
            timestamps: self.timestamps,
            colour: self.colour.enabled(is_terminal, no_color),
        })
    }
}

/// The longest an owner deadline may be, in seconds.
const MAX_SECONDS: u64 = 60;

/// A number of seconds, greater than 0 and at most [`MAX_SECONDS`], as a [`Duration`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Seconds(pub(super) Duration);

impl Seconds {
    /// Checks the value *before* it becomes a `Duration`: a NaN, an infinity, zero, a negative number
    /// or a number past the maximum is out of range, and none of them reaches `Duration`'s panicking
    /// constructors.
    pub(super) fn from_f64(value: f64) -> Option<Self> {
        let in_range = value.is_finite() && value > 0.0 && value <= 60.0;
        in_range
            .then(|| Duration::from_secs_f64(value))
            .filter(|duration| !duration.is_zero())
            .map(Self)
    }

    pub(super) fn from_u64(value: u64) -> Option<Self> {
        (1..=MAX_SECONDS)
            .contains(&value)
            .then(|| Self(Duration::from_secs(value)))
    }
}

impl<'de> Deserialize<'de> for Seconds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Number;

        impl Number {
            fn out_of_range<E: de::Error>(shown: impl fmt::Display) -> E {
                E::custom(format!(
                    "{shown} is out of range: expected a number of seconds greater than 0 and at most {MAX_SECONDS}"
                ))
            }
        }

        impl Visitor<'_> for Number {
            type Value = Seconds;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "a number of seconds greater than 0 and at most {MAX_SECONDS}"
                )
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Seconds, E> {
                Seconds::from_u64(value).ok_or_else(|| Self::out_of_range(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Seconds, E> {
                u64::try_from(value)
                    .ok()
                    .and_then(Seconds::from_u64)
                    .ok_or_else(|| Self::out_of_range(value))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Seconds, E> {
                Seconds::from_f64(value).ok_or_else(|| Self::out_of_range(value))
            }
        }

        deserializer.deserialize_any(Number)
    }
}

/// The keys of the `runtime` table.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RuntimeFields {
    #[serde(rename = "start_timeout")]
    start: Seconds,
    #[serde(rename = "stop_timeout")]
    stop: Seconds,
    #[serde(rename = "cleanup_timeout")]
    cleanup: Seconds,
}

impl Default for RuntimeFields {
    fn default() -> Self {
        Self {
            start: Seconds(Duration::from_secs(5)),
            stop: Seconds(Duration::from_secs(5)),
            cleanup: Seconds(Duration::from_secs(1)),
        }
    }
}

/// The `runtime` table.
#[derive(Debug, Default)]
pub(super) struct Runtime(pub(super) RuntimeFields);

impl<'de> Deserialize<'de> for Runtime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `runtime`").map(Runtime)
    }
}

/// The owner deadlines `ck-runtime` supervises the VMs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OwnerDeadlines {
    pub(crate) start: Duration,
    pub(crate) stop: Duration,
    pub(crate) cleanup: Duration,
}

impl Default for OwnerDeadlines {
    fn default() -> Self {
        Runtime::default().into()
    }
}

impl From<Runtime> for OwnerDeadlines {
    fn from(Runtime(fields): Runtime) -> Self {
        Self {
            start: fields.start.0,
            stop: fields.stop.0,
            cleanup: fields.cleanup.0,
        }
    }
}

/// A window backend named in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct BackendName(pub(super) Backend);

/// The text is not a backend name.
#[derive(Debug)]
pub(super) struct UnknownBackend(String);

impl fmt::Display for UnknownBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unknown backend {:?}: expected {}",
            self.0,
            Backend::NAMES
        )
    }
}

impl TryFrom<String> for BackendName {
    type Error = UnknownBackend;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Backend::from_name(&text)
            .map(Self)
            .ok_or(UnknownBackend(text))
    }
}

/// The keys of the `window` table: one optional key.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct WindowFields {
    pub(super) backend: Option<BackendName>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) mode: Option<String>,
}

/// The `window` table.
#[derive(Debug, Default)]
pub(super) struct Window(pub(super) WindowFields);

impl<'de> Deserialize<'de> for Window {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `window`").map(Window)
    }
}

/// `[input.bindings]`: action names to arrays of binding strings (design §7.1). A value that is not an array of
/// strings is a configuration error; what a binding string may say is `ck-input`'s rule.
#[derive(Debug, Default)]
pub(super) struct BindingsTable(pub(super) BTreeMap<String, Vec<String>>);

impl<'de> Deserialize<'de> for BindingsTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `input.bindings`").map(Self)
    }
}

/// The keys of the `input` table: one sub-table, `bindings`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct InputFields {
    pub(super) bindings: Option<BindingsTable>,
}

/// The `input` table.
#[derive(Debug, Default)]
pub(super) struct InputTable(pub(super) InputFields);

impl<'de> Deserialize<'de> for InputTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `input`").map(InputTable)
    }
}
