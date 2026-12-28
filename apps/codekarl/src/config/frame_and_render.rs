//! Frame pacing, UI/render, resource-limit and Lua VM TOML schema types.

use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use ck_render_2d::Filter as ImageFilter;
use ck_render_2d::SceneLimits;
use ck_resources::ResourceLimits;
use ck_window::{SettingsError, UpdateSettings};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer};

use super::{
    DEFAULT_BINDLESS_TEXTURE_SLOTS, DEFAULT_MAX_EXTRA_REVISIONS, DEFAULT_MAX_TEXTURES, table_only,
};

/// The default `[frame]` rate, in updates per second (design §7.1).
pub(super) const DEFAULT_UPDATES_PER_SECOND: u32 = 60;
/// The most updates per second `[frame]` allows.
const MAX_UPDATES_PER_SECOND: u32 = 240;
/// The default `[frame]` largest delivered delta, in seconds (design §7.1).
const DEFAULT_MAX_DELTA_SECONDS: f64 = 0.1;
/// The largest `max_delta_seconds` `[frame]` allows.
const MAX_DELTA_SECONDS: f64 = 1.0;

/// `updates_per_second`: an integer from 1 to [`MAX_UPDATES_PER_SECOND`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rate(pub(super) u32);

impl<'de> Deserialize<'de> for Rate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Number;

        impl Number {
            fn refused<E: de::Error>(shown: impl fmt::Display) -> E {
                E::custom(format!(
                    "updates_per_second {shown} is out of range: expected an integer from 1 to {MAX_UPDATES_PER_SECOND}"
                ))
            }
        }

        impl Visitor<'_> for Number {
            type Value = Rate;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "updates_per_second as an integer from 1 to {MAX_UPDATES_PER_SECOND}"
                )
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Rate, E> {
                u32::try_from(value)
                    .ok()
                    .filter(|rate| (1..=MAX_UPDATES_PER_SECOND).contains(rate))
                    .map(Rate)
                    .ok_or_else(|| Self::refused(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Rate, E> {
                u64::try_from(value)
                    .map_err(|_| Self::refused(value))
                    .and_then(|value| self.visit_u64(value))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Rate, E> {
                // A float is not an integer rate, whatever its value.
                Err(E::custom(format!(
                    "updates_per_second {value} must be an integer from 1 to {MAX_UPDATES_PER_SECOND}, not a float"
                )))
            }
        }

        deserializer.deserialize_any(Number)
    }
}

/// `max_delta_seconds`: a finite number from [`MIN_DELTA_SECONDS`] (one nanosecond, the timer's resolution) to
/// [`MAX_DELTA_SECONDS`]. A positive value below the minimum is refused **before** it becomes a `Duration`, so the limit
/// means what it says and does not depend on how a float rounds to a duration (a value just under one nanosecond would
/// round up to it, one under half of it down to zero).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MaxDelta(pub(super) Duration);

/// The smallest `max_delta_seconds` as a timer duration: one nanosecond.
const MIN_DELTA_SECONDS: f64 = 1e-9;

/// Why a `max_delta_seconds` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaxDeltaRefusal {
    /// Not finite, not greater than 0, or greater than [`MAX_DELTA_SECONDS`].
    Range,
    /// Greater than 0 but below [`MIN_DELTA_SECONDS`], the timer's resolution.
    BelowResolution,
}

impl MaxDelta {
    fn from_f64(value: f64) -> Result<Self, MaxDeltaRefusal> {
        if !(value.is_finite() && value > 0.0 && value <= MAX_DELTA_SECONDS) {
            return Err(MaxDeltaRefusal::Range);
        }
        if value < MIN_DELTA_SECONDS {
            return Err(MaxDeltaRefusal::BelowResolution);
        }
        Ok(Self(Duration::from_secs_f64(value)))
    }
}

impl<'de> Deserialize<'de> for MaxDelta {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Number;

        impl Number {
            fn refused<E: de::Error>(shown: impl fmt::Display) -> E {
                E::custom(format!(
                    "max_delta_seconds {shown} is out of range: expected a number greater than 0 and at most {MAX_DELTA_SECONDS}"
                ))
            }

            fn refused_by<E: de::Error>(shown: f64, why: MaxDeltaRefusal) -> E {
                match why {
                    MaxDeltaRefusal::Range => Self::refused(shown),
                    MaxDeltaRefusal::BelowResolution => E::custom(format!(
                        "max_delta_seconds {shown} is below the timer resolution: the smallest accepted value is {MIN_DELTA_SECONDS} (one nanosecond)"
                    )),
                }
            }
        }

        impl Visitor<'_> for Number {
            type Value = MaxDelta;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "max_delta_seconds as a number greater than 0 and at most {MAX_DELTA_SECONDS}"
                )
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<MaxDelta, E> {
                // Only 1 is in range; anything larger is refused by the range itself.
                if value == 1 {
                    MaxDelta::from_f64(1.0).map_err(|why| Self::refused_by(1.0, why))
                } else {
                    Err(Self::refused(value))
                }
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<MaxDelta, E> {
                u64::try_from(value)
                    .map_err(|_| Self::refused(value))
                    .and_then(|value| self.visit_u64(value))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<MaxDelta, E> {
                MaxDelta::from_f64(value).map_err(|why| Self::refused_by(value, why))
            }
        }

        deserializer.deserialize_any(Number)
    }
}

/// The least `fps_limit` (CK-313), in frames per second.
pub(crate) const MIN_FPS_LIMIT: u32 = 30;
/// The most `fps_limit` allows.
pub(crate) const MAX_FPS_LIMIT: u32 = 240;

/// `fps_limit`: a whole number from [`MIN_FPS_LIMIT`] to [`MAX_FPS_LIMIT`] (the most frames drawn per second), or the text
/// `"none"` (no limit, a frame per display refresh). It limits the drawing only, not `updates_per_second`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FpsLimit(pub(super) Option<u32>);

impl<'de> Deserialize<'de> for FpsLimit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Value;

        impl Value {
            fn refused<E: de::Error>(shown: impl fmt::Display) -> E {
                E::custom(format!(
                    "fps_limit {shown} is not accepted: expected an integer from {MIN_FPS_LIMIT} to {MAX_FPS_LIMIT} or \"none\""
                ))
            }
        }

        impl Visitor<'_> for Value {
            type Value = FpsLimit;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "fps_limit as an integer from {MIN_FPS_LIMIT} to {MAX_FPS_LIMIT} or \"none\""
                )
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<FpsLimit, E> {
                u32::try_from(value)
                    .ok()
                    .filter(|limit| (MIN_FPS_LIMIT..=MAX_FPS_LIMIT).contains(limit))
                    .map(|limit| FpsLimit(Some(limit)))
                    .ok_or_else(|| Self::refused(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<FpsLimit, E> {
                u64::try_from(value)
                    .map_err(|_| Self::refused(value))
                    .and_then(|value| self.visit_u64(value))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<FpsLimit, E> {
                // A fraction is not a rate, whatever its value.
                Err(Self::refused(value))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<FpsLimit, E> {
                if value == "none" {
                    Ok(FpsLimit(None))
                } else {
                    Err(Self::refused(format!("{value:?}")))
                }
            }
        }

        deserializer.deserialize_any(Value)
    }
}

/// The `frame.vsync` setting: only a boolean is accepted, with the key named on refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Vsync(pub(super) bool);

impl<'de> Deserialize<'de> for Vsync {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Value;

        impl Visitor<'_> for Value {
            type Value = Vsync;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("vsync must be a boolean")
            }

            fn visit_bool<E: de::Error>(self, enabled: bool) -> Result<Vsync, E> {
                Ok(Vsync(enabled))
            }
        }

        deserializer.deserialize_bool(Value)
    }
}

/// The keys of the `frame` table (design §7.1).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct FrameFields {
    pub(super) updates_per_second: Option<Rate>,
    pub(super) max_delta_seconds: Option<MaxDelta>,
    pub(super) fps_limit: Option<FpsLimit>,
    pub(super) vsync: Option<Vsync>,
}

/// The `frame` table.
#[derive(Debug, Default)]
pub(super) struct FrameTable(pub(super) FrameFields);

impl<'de> Deserialize<'de> for FrameTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `frame`").map(FrameTable)
    }
}

/// What the file says about the paced UI update, with the defaults filled in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameConfig {
    /// The target rate, 1 to 240.
    pub(crate) updates_per_second: u32,
    /// The largest delta a callback is given, greater than 0 and at most one second.
    pub(crate) max_delta: Duration,
}

impl Default for FrameConfig {
    fn default() -> Self {
        Self {
            updates_per_second: DEFAULT_UPDATES_PER_SECOND,
            max_delta: Duration::from_secs_f64(DEFAULT_MAX_DELTA_SECONDS),
        }
    }
}

impl FrameConfig {
    /// The loop's pacing settings: a new update source, **off** (no update is posted, and no timed wake happens,
    /// until the control is turned on).
    ///
    /// # Errors
    ///
    /// Never for a value read from a file (the ranges are inside the loop's own); the error is the loop's.
    pub(crate) fn update_settings(&self) -> Result<UpdateSettings, SettingsError> {
        UpdateSettings::new(self.updates_per_second, self.max_delta)
    }
}

/// The keys of the `ui` table: `scale`, the highest UI scale to use (1, 1.5 or 2; the scale in use is the largest the window allows, or
/// this when it is lower), read at startup only.
///
/// `points_per_pixel` and `font_points_per_pixel` are accepted only to be refused by name, so any value of either is read here.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct UiFields {
    pub(super) scale: Option<toml::Value>,
    pub(super) list_look: Option<String>,
    pub(super) place_names: Option<String>,
    pub(super) points_per_pixel: Option<toml::Value>,
    pub(super) font_points_per_pixel: Option<toml::Value>,
    pub(super) tooltips: Option<toml::Value>,
}

/// The `ui` table.
#[derive(Debug, Default)]
pub(super) struct UiTable(pub(super) UiFields);

impl<'de> Deserialize<'de> for UiTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `ui`").map(UiTable)
    }
}

/// A sampling filter named in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct FilterName(pub(super) ImageFilter);

impl TryFrom<String> for FilterName {
    type Error = ck_render_2d::UnknownFilter;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse().map(Self)
    }
}

/// The keys of the `render` table (design §6): the sampling filter, assets directory and scene cap.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RenderFields {
    pub(super) filter: Option<FilterName>,
    pub(super) assets: Option<String>,
    pub(super) max_quads: Option<u64>,
    pub(super) max_groups: Option<u64>,
    pub(super) bindless_texture_slots: Option<u64>,
}

/// The `render` table.
#[derive(Debug, Default)]
pub(super) struct RenderTable(pub(super) RenderFields);

impl<'de> Deserialize<'de> for RenderTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `render`").map(RenderTable)
    }
}

/// What the file says about rendering, with the defaults filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RenderConfig {
    /// How images are sampled (`nearest` unless the file says `linear`).
    pub(crate) filter: ImageFilter,
    /// The assets directory: the file's `assets` (default `assets`) relative to the configuration file's
    /// directory. `None` without a configuration file, where there is no directory to be relative to; the first
    /// `render.quad` then raises an error saying so.
    pub(crate) assets: Option<PathBuf>,
    /// Maximum quads in one scene.
    pub(crate) max_quads: u32,
    /// Maximum groups in one scene, the base group not counted (milestone 8, slice 4).
    pub(crate) max_groups: u32,
    /// The entry count of the bindless texture tables (design §7.1): at least `max_textures + max_extra_revisions + 1` (the
    /// checker's slot 0), checked at configuration time against the `[resources]` values.
    pub(crate) bindless_texture_slots: u32,
}

/// The bindless table's slot range (the backend's `BindlessLimits::validate`; this application cannot import it without
/// depending on the Metal backend crate, so the two are kept aligned by hand and by a test that parses both ends).
const BINDLESS_TEXTURE_SLOTS: std::ops::RangeInclusive<u64> = 2..=1_000_000;

/// Checks `[render] bindless_texture_slots` against the range and the §7.1 rule, without overflow; the refusal names the
/// three numbers.
pub(super) fn bindless_slots(
    path: &Path,
    requested: Option<u64>,
    resources: &ResourceConfig,
) -> Result<u32, String> {
    let slots = requested.unwrap_or(u64::from(DEFAULT_BINDLESS_TEXTURE_SLOTS));
    if !BINDLESS_TEXTURE_SLOTS.contains(&slots) {
        return Err(format!(
            "{}: [render]: bindless_texture_slots={slots} is outside 2..=1000000",
            path.display()
        ));
    }
    let max_textures = resources.service.max_textures;
    let max_extra = u32::try_from(resources.max_extra_revisions).ok();
    let required = max_extra
        .and_then(|extra| max_textures.checked_add(extra))
        .and_then(|sum| sum.checked_add(1));
    match required {
        Some(required) if slots >= u64::from(required) => u32::try_from(slots).map_err(|_| {
            format!(
                "{}: [render]: bindless_texture_slots={slots} does not fit u32",
                path.display()
            )
        }),
        Some(required) => Err(format!(
            "{}: [render]: bindless_texture_slots={slots} is below max_textures={max_textures} + max_extra_revisions={} + 1 \
             (the checker's slot) = {required}",
            path.display(),
            resources.max_extra_revisions
        )),
        None => Err(format!(
            "{}: [render]: max_textures={max_textures} + max_extra_revisions={} + 1 overflows u32, so no \
             bindless_texture_slots={slots} can cover it",
            path.display(),
            resources.max_extra_revisions
        )),
    }
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            filter: ImageFilter::Nearest,
            assets: None,
            max_quads: SceneLimits::DEFAULT.max_quads,
            max_groups: SceneLimits::DEFAULT.max_groups,
            bindless_texture_slots: DEFAULT_BINDLESS_TEXTURE_SLOTS,
        }
    }
}

/// Optional resource-service and backend limits from `[resources]`.
#[derive(Debug, Default, Deserialize, Copy, Clone)]
#[serde(deny_unknown_fields, default)]
pub(super) struct ResourceFields {
    pub(super) max_textures: Option<u64>,
    pub(super) max_pending_jobs: Option<u64>,
    pub(super) decode_workers: Option<u64>,
    pub(super) cpu_pixel_bytes: Option<u64>,
    pub(super) metadata_bytes: Option<u64>,
    // Keep these ranges and cross-field rules aligned with the backend TextureLimits::validate from CK-112;
    // this application cannot import that validator without depending on the Metal backend crate.
    pub(super) max_prepared_images: Option<u64>,
    pub(super) max_upload_images_per_batch: Option<u64>,
    pub(super) max_upload_bytes_per_batch: Option<u64>,
    pub(super) staging_bytes: Option<u64>,
    pub(super) texture_bytes: Option<u64>,
    pub(super) max_extra_revisions: Option<u64>,
    pub(super) max_adoptions_per_frame: Option<u64>,
    pub(super) binding_geometry_bytes: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct ResourceTable(pub(super) ResourceFields);

impl<'de> Deserialize<'de> for ResourceTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `resources`").map(ResourceTable)
    }
}

/// Limits configured for the resource service and later native backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResourceConfig {
    pub(crate) service: ResourceLimits,
    pub(crate) max_prepared_images: usize,
    pub(crate) max_upload_images_per_batch: usize,
    pub(crate) max_upload_bytes_per_batch: u64,
    pub(crate) staging_bytes: u64,
    pub(crate) texture_bytes: u64,
    pub(crate) max_extra_revisions: usize,
    pub(crate) max_adoptions_per_frame: usize,
    pub(crate) binding_geometry_bytes: u64,
}

impl Default for ResourceConfig {
    fn default() -> Self {
        Self {
            service: ResourceLimits {
                max_textures: DEFAULT_MAX_TEXTURES,
                ..ResourceLimits::DEFAULT
            },
            max_prepared_images: 256,
            max_upload_images_per_batch: 128,
            max_upload_bytes_per_batch: 16 * 1024 * 1024,
            staging_bytes: 128 * 1024 * 1024,
            texture_bytes: 2 * 1024 * 1024 * 1024,
            max_extra_revisions: DEFAULT_MAX_EXTRA_REVISIONS,
            max_adoptions_per_frame: 256,
            binding_geometry_bytes: 128 * 1024 * 1024,
        }
    }
}

impl ResourceConfig {
    pub(super) fn parse(fields: ResourceFields) -> Result<Self, String> {
        let defaults = Self::default();
        let config = Self {
            service: ResourceLimits {
                max_textures: u32_value(
                    "max_textures",
                    fields.max_textures,
                    u64::from(defaults.service.max_textures),
                    1,
                    1_048_576,
                )?,
                max_pending_jobs: u32_value(
                    "max_pending_jobs",
                    fields.max_pending_jobs,
                    u64::from(defaults.service.max_pending_jobs),
                    1,
                    1_048_576,
                )?,
                decode_workers: u32_value(
                    "decode_workers",
                    fields.decode_workers,
                    u64::from(defaults.service.decode_workers),
                    1,
                    16,
                )?,
                cpu_pixel_bytes: bounded(
                    "cpu_pixel_bytes",
                    fields.cpu_pixel_bytes,
                    defaults.service.cpu_pixel_bytes,
                    64 << 20,
                    64 << 30,
                )?,
                metadata_bytes: bounded(
                    "metadata_bytes",
                    fields.metadata_bytes,
                    defaults.service.metadata_bytes,
                    1 << 20,
                    16 << 30,
                )?,
            },
            max_prepared_images: usize_value(
                "max_prepared_images",
                fields.max_prepared_images,
                defaults.max_prepared_images as u64,
                2,
                4096,
            )?,
            max_upload_images_per_batch: usize_value(
                "max_upload_images_per_batch",
                fields.max_upload_images_per_batch,
                defaults.max_upload_images_per_batch as u64,
                1,
                2048,
            )?,
            max_upload_bytes_per_batch: bounded(
                "max_upload_bytes_per_batch",
                fields.max_upload_bytes_per_batch,
                defaults.max_upload_bytes_per_batch,
                1 << 20,
                256 << 20,
            )?,
            staging_bytes: bounded(
                "staging_bytes",
                fields.staging_bytes,
                defaults.staging_bytes,
                128 << 20,
                4 << 30,
            )?,
            texture_bytes: bounded(
                "texture_bytes",
                fields.texture_bytes,
                defaults.texture_bytes,
                64 << 20,
                64 << 30,
            )?,
            max_extra_revisions: usize_value(
                "max_extra_revisions",
                fields.max_extra_revisions,
                defaults.max_extra_revisions as u64,
                1,
                65_536,
            )?,
            max_adoptions_per_frame: usize_value(
                "max_adoptions_per_frame",
                fields.max_adoptions_per_frame,
                defaults.max_adoptions_per_frame as u64,
                1,
                65_536,
            )?,
            binding_geometry_bytes: bounded(
                "binding_geometry_bytes",
                fields.binding_geometry_bytes,
                defaults.binding_geometry_bytes,
                1 << 20,
                4 << 30,
            )?,
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), String> {
        if self.max_prepared_images < self.max_upload_images_per_batch.saturating_mul(2) {
            return Err(format!(
                "[resources]: max_prepared_images={} must be at least twice max_upload_images_per_batch={}",
                self.max_prepared_images, self.max_upload_images_per_batch
            ));
        }
        if self.max_upload_bytes_per_batch > self.staging_bytes / 2 {
            return Err(format!(
                "[resources]: max_upload_bytes_per_batch={} exceeds staging_bytes/2={}",
                self.max_upload_bytes_per_batch,
                self.staging_bytes / 2
            ));
        }
        self.service
            .validate()
            .map_err(|error| format!("[resources]: {error}"))?;
        Ok(())
    }
}

pub(super) fn bounded(
    name: &str,
    value: Option<u64>,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, String> {
    let value = value.unwrap_or(default);
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "[resources]: {name}={value} is outside {min}..={max}"
        ))
    }
}

pub(super) fn u32_value(
    name: &str,
    value: Option<u64>,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u32, String> {
    u32::try_from(bounded(name, value, default, min, max)?)
        .map_err(|_| format!("[resources]: {name} does not fit u32"))
}

pub(super) fn usize_value(
    name: &str,
    value: Option<u64>,
    default: u64,
    min: u64,
    max: u64,
) -> Result<usize, String> {
    usize::try_from(bounded(name, value, default, min, max)?)
        .map_err(|_| format!("[resources]: {name} does not fit usize"))
}

/// The directory `assets` names when it is not given.
pub(super) const DEFAULT_ASSETS: &str = "assets";

/// The name of a VM: a key of the `lua` table. It follows `ck-lua`'s rule: lowercase letters, digits
/// and `_`, and not empty.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct VmName(pub(super) String);

/// The text is not a VM name.
#[derive(Debug)]
pub(super) struct InvalidVmName(String);

impl fmt::Display for InvalidVmName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid VM name {:?}: use lowercase letters, digits and `_`",
            self.0
        )
    }
}

impl TryFrom<String> for VmName {
    type Error = InvalidVmName;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let valid = !text.is_empty()
            && text
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
        if valid {
            Ok(Self(text))
        } else {
            Err(InvalidVmName(text))
        }
    }
}

/// The keys of a `lua.<name>` table: exactly one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VmFields {
    pub(super) entry: String,
}

/// A `lua.<name>` table.
#[derive(Debug)]
pub(super) struct Vm(pub(super) VmFields);

impl<'de> Deserialize<'de> for Vm {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `lua.<name>`").map(Vm)
    }
}

/// One configured VM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VmConfig {
    pub(crate) name: String,
    /// The entry script: absolute or relative as written when absolute, otherwise joined to the
    /// directory of the configuration file.
    pub(crate) entry: PathBuf,
}
