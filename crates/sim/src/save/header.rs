//! Save metadata, view choices and TOML header encoding and validation.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{MAGIC, SaveError};
use crate::calendar::{Date, GameTime};

const FORMAT: i64 = 4;

/// View layers saved with the game, outside its simulation digest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapLayers {
    /// Whether rivers are drawn.
    pub rivers: bool,
    /// Whether roads are drawn.
    pub roads: bool,
    /// Whether expeditions are drawn.
    #[serde(default)]
    pub expeditions: bool,
}

/// Sort used by the event log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogSort {
    /// Chronological order.
    #[default]
    Default,
    /// Sort by time.
    Time,
    /// Sort by peak strength.
    Strength,
}

/// Event-log choices, outside the simulation state and digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogChoices {
    /// Whether the strength filter is enabled.
    pub storms: bool,
    /// Minimum peak strength in knots.
    pub threshold: u8,
    /// Whether blights are visible.
    pub blights: bool,
    /// The selected sort.
    pub sort: LogSort,
    /// Whether that sort runs descending.
    pub descending: bool,
}
impl Default for LogChoices {
    fn default() -> Self {
        Self {
            storms: true,
            threshold: 34,
            blights: false,
            sort: LogSort::Default,
            descending: false,
        }
    }
}
impl LogChoices {
    pub(super) fn validate(self) -> Result<Self, SaveError> {
        if self.threshold > 64 {
            return Err(malformed("log.threshold is outside 0..=64"));
        }
        if self.sort == LogSort::Default && self.descending {
            return Err(malformed("log.direction is invalid for default sort"));
        }
        Ok(self)
    }
}

/// The header of a save: what identifies the game it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveMeta {
    /// The name shown for this save. It is outside the simulation state digest.
    pub name: String,
    /// The UTC RFC 3339 time, to the second, when the save was written.
    pub written: String,
    /// The build id. A save loads only into the build that wrote it.
    pub build: String,
    /// The scenario id.
    pub scenario: String,
    /// The scenario content hash: lower-case hexadecimal, supplied by the caller.
    pub scenario_hash: String,
    /// The map content hash: lower-case hexadecimal, supplied by the caller.
    pub map_hash: String,
    /// The gameplay scripts' content hash: lower-case hexadecimal, supplied by the caller.
    pub scripts_hash: String,
    /// The shared simulation rules' content hash: lower-case hexadecimal, supplied by the caller.
    pub rules_hash: String,
    /// The date the scenario starts on.
    pub start: Date,
    /// The master seed.
    pub seed: u64,
    /// Saved view layers.
    pub layers: MapLayers,
    /// Saved event-log choices.
    pub log: LogChoices,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeaderToml {
    format: i64,
    name: String,
    written: String,
    date: String,
    build: String,
    scenario: String,
    scenario_hash: String,
    map_hash: String,
    scripts_hash: String,
    rules_hash: String,
    tick: i64,
    seed: String,
    start: StartToml,
    layers: MapLayers,
    log: Option<toml::Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartToml {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
}

/// A bounded, lenient read of only the save header, for a catalog that must show old and future formats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveHeader {
    /// The format when the header supplies an integer.
    pub format: Option<i64>,
    /// The build when the header supplies a string.
    pub build: Option<String>,
    /// The four compatibility hashes, when present as strings.
    pub content_hashes: [Option<String>; 4],
    /// The displayed save name, when present as a string.
    pub name: Option<String>,
    /// The UTC time, when present as a string.
    pub written: Option<String>,
    /// The in-game date, when present as a string.
    pub date: Option<String>,
}

impl SaveHeader {
    /// Reads the magic, length and bounded TOML header from `reader`, without reading any save sections.
    ///
    /// # Errors
    /// Returns a save error for a bad or incomplete prefix, a too-large header, or invalid UTF-8/TOML.
    ///
    /// # Panics
    /// This function does not panic when passed arbitrary input.
    pub fn read_from(reader: &mut impl std::io::Read) -> Result<Self, SaveError> {
        let mut prefix = [0; 12];
        reader
            .read_exact(&mut prefix)
            .map_err(|_| SaveError::Truncated)?;
        if prefix[..8] != MAGIC {
            return Err(SaveError::BadMagic);
        }
        let length = u32::from_le_bytes([prefix[8], prefix[9], prefix[10], prefix[11]]) as usize;
        if length > 65_536 {
            return Err(malformed("header exceeds 65536 bytes"));
        }
        let mut bytes = vec![0; length];
        reader
            .read_exact(&mut bytes)
            .map_err(|_| SaveError::Truncated)?;
        let text = std::str::from_utf8(&bytes).map_err(malformed)?;
        let value: toml::Value = toml::from_str(text).map_err(malformed)?;
        let table = value
            .as_table()
            .ok_or_else(|| malformed("header is not a TOML table"))?;
        let string = |key: &str| {
            table
                .get(key)
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        };
        let integer = |key: &str| table.get(key).and_then(toml::Value::as_integer);
        Ok(Self {
            format: integer("format"),
            build: string("build"),
            content_hashes: [
                string("scenario_hash"),
                string("map_hash"),
                string("scripts_hash"),
                string("rules_hash"),
            ],
            name: string("name"),
            written: string("written"),
            date: string("date"),
        })
    }
}

pub(super) fn malformed(reason: impl fmt::Display) -> SaveError {
    SaveError::MalformedHeader {
        reason: reason.to_string(),
    }
}

fn is_lower_hex(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The seed as exactly 16 lower-case hexadecimal digits: TOML integers are signed, and a seed uses the full `u64`.
fn seed_text(seed: u64) -> String {
    format!("{seed:016x}")
}

fn parse_seed(text: &str) -> Result<u64, SaveError> {
    if text.len() != 16 || !is_lower_hex(text) {
        return Err(malformed(format!(
            "seed `{text}` is not 16 lower-case hexadecimal digits"
        )));
    }
    u64::from_str_radix(text, 16).map_err(malformed)
}

fn check_meta(meta: &SaveMeta, tick: u64) -> Result<(), SaveError> {
    meta.log.validate()?;
    let name_length = meta.name.chars().count();
    if !(1..=48).contains(&name_length)
        || meta.name.chars().any(char::is_control)
        || meta.name.trim_matches(' ') != meta.name
    {
        return Err(malformed(
            "name must be 1 to 48 non-control characters with no edge spaces",
        ));
    }
    if !is_utc_rfc3339_second(&meta.written) {
        return Err(malformed(
            "written is not a UTC RFC 3339 timestamp to the second",
        ));
    }
    for (name, hash) in [
        ("scenario_hash", &meta.scenario_hash),
        ("map_hash", &meta.map_hash),
        ("scripts_hash", &meta.scripts_hash),
        ("rules_hash", &meta.rules_hash),
    ] {
        if !is_lower_hex(hash) {
            return Err(malformed(format!("{name} is not lower-case hexadecimal")));
        }
    }
    GameTime::from_date(meta.start).map_err(malformed)?;
    GameTime::from_hours(tick).date().map_err(malformed)?;
    Ok(())
}

fn is_utc_rfc3339_second(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 20
        || ![(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')]
            .iter()
            .all(|&(index, separator)| bytes[index] == separator)
        || bytes[19] != b'Z'
        || bytes
            .iter()
            .enumerate()
            .any(|(index, byte)| ![4, 7, 10, 13, 16, 19].contains(&index) && !byte.is_ascii_digit())
    {
        return false;
    }
    let pair = |at: usize| u16::from(bytes[at] - b'0') * 10 + u16::from(bytes[at + 1] - b'0');
    let year = u16::from(bytes[0] - b'0') * 1_000
        + u16::from(bytes[1] - b'0') * 100
        + u16::from(bytes[2] - b'0') * 10
        + u16::from(bytes[3] - b'0');
    let month = pair(5);
    let day = pair(8);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    year > 0
        && (1..=days_in_month).contains(&day)
        && pair(11) <= 23
        && pair(14) <= 59
        && pair(17) <= 59
}

fn game_date(tick: u64) -> Result<String, SaveError> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let date = GameTime::from_hours(tick).date().map_err(malformed)?;
    let month = MONTHS
        .get(usize::from(date.month - 1))
        .ok_or_else(|| malformed("month is outside the calendar"))?;
    Ok(format!("{} {month} {}", date.day, date.year))
}

pub(super) fn write_header(meta: &SaveMeta, tick: u64) -> Result<String, SaveError> {
    check_meta(meta, tick)?;
    let header = HeaderToml {
        layers: meta.layers,
        log: Some(toml::Value::try_from(meta.log).map_err(malformed)?),
        format: FORMAT,
        name: meta.name.clone(),
        written: meta.written.clone(),
        date: game_date(tick)?,
        build: meta.build.clone(),
        scenario: meta.scenario.clone(),
        scenario_hash: meta.scenario_hash.clone(),
        map_hash: meta.map_hash.clone(),
        scripts_hash: meta.scripts_hash.clone(),
        rules_hash: meta.rules_hash.clone(),
        tick: i64::try_from(tick).map_err(malformed)?,
        seed: seed_text(meta.seed),
        start: StartToml {
            year: meta.start.year,
            month: meta.start.month,
            day: meta.start.day,
            hour: meta.start.hour,
        },
    };
    toml::to_string(&header).map_err(malformed)
}

pub(super) fn read_header(bytes: &[u8]) -> Result<(SaveMeta, u64, Option<toml::Value>), SaveError> {
    let text = str::from_utf8(bytes).map_err(malformed)?;
    let probe: toml::Value = toml::from_str(text).map_err(malformed)?;
    let format = probe
        .get("format")
        .and_then(toml::Value::as_integer)
        .ok_or_else(|| malformed("format is missing or is not an integer"))?;
    if format != FORMAT {
        return Err(SaveError::UnknownFormat { found: format });
    }
    let header: HeaderToml = toml::from_str(text).map_err(malformed)?;
    let tick = u64::try_from(header.tick).map_err(malformed)?;
    let meta = SaveMeta {
        layers: header.layers,
        log: LogChoices::default(),
        name: header.name,
        written: header.written,
        build: header.build,
        scenario: header.scenario,
        scenario_hash: header.scenario_hash,
        map_hash: header.map_hash,
        scripts_hash: header.scripts_hash,
        rules_hash: header.rules_hash,
        start: Date {
            year: header.start.year,
            month: header.start.month,
            day: header.start.day,
            hour: header.start.hour,
        },
        seed: parse_seed(&header.seed)?,
    };
    check_meta(&meta, tick)?;
    if header.date != game_date(tick)? {
        return Err(malformed("date does not match the saved tick"));
    }
    Ok((meta, tick, header.log))
}
