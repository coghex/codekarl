//! Exact TOML decoding and genetic trait-rule parsing.

use std::collections::BTreeMap;

use super::{Dominance, Graded, MAX_GRADED_LEVEL, Mendelian, Mode, PPB, ShowsIn, attribute_index};
use crate::DataError;

use toml::de::{DeTable, DeValue};

// ---------------------------------------------------------------------------------------------------------------------
// Parsing

#[derive(Debug)]
pub(crate) enum Node {
    Int(String),
    Float(String),
    Text(String),
    Array(Vec<Node>),
    Table(BTreeMap<String, Node>),
    Bool(bool),
    Other(&'static str),
}

pub(crate) type Table = BTreeMap<String, Node>;

fn convert(value: &DeValue<'_>) -> Node {
    match value {
        DeValue::String(text) => Node::Text(text.as_ref().to_owned()),
        DeValue::Integer(number) if number.radix() == 10 => Node::Int(number.as_str().to_owned()),
        DeValue::Integer(_) => Node::Other("a non-decimal integer"),
        DeValue::Float(number) => Node::Float(number.as_str().to_owned()),
        DeValue::Boolean(value) => Node::Bool(*value),
        DeValue::Datetime(_) => Node::Other("a datetime"),
        DeValue::Array(items) => {
            Node::Array(items.iter().map(|item| convert(item.get_ref())).collect())
        }
        DeValue::Table(table) => Node::Table(convert_table(table)),
    }
}

fn convert_table(table: &DeTable<'_>) -> Table {
    table
        .iter()
        .map(|(key, value)| (key.get_ref().as_ref().to_owned(), convert(value.get_ref())))
        .collect()
}

pub(crate) struct Source<'a> {
    pub(crate) file: &'a str,
}

impl Source<'_> {
    pub(crate) fn error(&self, entry: impl Into<String>, problem: impl Into<String>) -> DataError {
        DataError {
            file: self.file.to_owned(),
            entry: entry.into(),
            problem: problem.into(),
        }
    }

    pub(crate) fn document(&self, text: &str) -> Result<Table, DataError> {
        let table = DeTable::parse(text)
            .map_err(|error| self.error("<document>", error.message().to_owned()))?;
        Ok(convert_table(table.get_ref()))
    }

    pub(crate) fn table<'t>(&self, node: &'t Node, entry: &str) -> Result<&'t Table, DataError> {
        match node {
            Node::Table(table) => Ok(table),
            other => Err(self.error(
                entry,
                format!("expected a table, found {}", describe(other)),
            )),
        }
    }

    pub(crate) fn text<'t>(&self, node: &'t Node, entry: &str) -> Result<&'t str, DataError> {
        match node {
            Node::Text(text) => Ok(text),
            other => Err(self.error(
                entry,
                format!("expected a string, found {}", describe(other)),
            )),
        }
    }

    /// A number as an exact scaled integer (`scale` decimal places).
    pub(crate) fn scaled(&self, node: &Node, entry: &str, scale: usize) -> Result<i128, DataError> {
        match node {
            Node::Int(text) | Node::Float(text) => {
                decimal(text, scale).map_err(|problem| self.error(entry, problem))
            }
            other => Err(self.error(
                entry,
                format!("expected a number, found {}", describe(other)),
            )),
        }
    }

    /// A probability or rate in ppb: 0..=1, at most nine decimal places.
    pub(crate) fn ppb(&self, node: &Node, entry: &str) -> Result<u32, DataError> {
        let value = self.scaled(node, entry, 9)?;
        u32::try_from(value)
            .ok()
            .filter(|value| *value <= PPB)
            .ok_or_else(|| self.error(entry, "a probability must lie in 0..1"))
    }

    /// A fraction in thousandths: 0..=1.
    pub(crate) fn unit_milli(&self, node: &Node, entry: &str) -> Result<u32, DataError> {
        let value = self.scaled(node, entry, 3)?;
        u32::try_from(value)
            .ok()
            .filter(|value| *value <= 1000)
            .ok_or_else(|| self.error(entry, "the value must lie in 0..1"))
    }

    /// A non-negative quantity in thousandths (a spread or a parameter).
    pub(crate) fn milli_non_negative(&self, node: &Node, entry: &str) -> Result<i64, DataError> {
        let value = self.scaled(node, entry, 3)?;
        if value < 0 {
            return Err(self.error(entry, "the value must not be negative"));
        }
        i64::try_from(value).map_err(|_| self.error(entry, "the value is too large"))
    }

    pub(crate) fn milli(&self, node: &Node, entry: &str) -> Result<i64, DataError> {
        let value = self.scaled(node, entry, 3)?;
        i64::try_from(value).map_err(|_| self.error(entry, "the value is too large"))
    }

    /// A non-negative multiplier in thousandths, not limited to 1.
    pub(crate) fn multiplier(&self, node: &Node, entry: &str) -> Result<u32, DataError> {
        let value = self.scaled(node, entry, 3)?;
        if value < 0 {
            return Err(self.error(entry, "a multiplier must not be negative"));
        }
        u32::try_from(value).map_err(|_| self.error(entry, "the multiplier is too large"))
    }

    pub(crate) fn boolean(&self, node: &Node, entry: &str) -> Result<bool, DataError> {
        match node {
            Node::Bool(value) => Ok(*value),
            other => Err(self.error(
                entry,
                format!("expected true or false, found {}", describe(other)),
            )),
        }
    }

    pub(crate) fn integer(&self, node: &Node, entry: &str) -> Result<i128, DataError> {
        match node {
            Node::Int(text) => decimal(text, 0).map_err(|problem| self.error(entry, problem)),
            other => Err(self.error(
                entry,
                format!("expected an integer, found {}", describe(other)),
            )),
        }
    }
}

fn describe(node: &Node) -> &'static str {
    match node {
        Node::Int(_) => "an integer",
        Node::Float(_) => "a float",
        Node::Text(_) => "a string",
        Node::Table(_) => "a table",
        Node::Array(_) => "an array",
        Node::Bool(_) => "a boolean",
        Node::Other(what) => what,
    }
}

/// Parse a plain decimal (`-12`, `0.0001`) exactly to an integer with `scale` decimal places. A value with more decimal
/// places than `scale`, an exponent, `inf`/`nan` or a digit separator is refused.
fn decimal(text: &str, scale: usize) -> Result<i128, String> {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
    let plain = !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.bytes().all(|b| b.is_ascii_digit())
        && !body.ends_with('.');
    if !plain {
        return Err(format!("`{text}` is not a plain decimal number"));
    }
    if fraction.len() > scale {
        return Err(format!("`{text}` has more than {scale} decimal places"));
    }
    let mut value = 0_i128;
    for digit in whole.bytes().chain(fraction.bytes()) {
        value = value
            .checked_mul(10)
            .and_then(|value| value.checked_add(i128::from(digit - b'0')))
            .ok_or_else(|| format!("`{text}` is too large"))?;
    }
    for _ in fraction.len()..scale {
        value = value
            .checked_mul(10)
            .ok_or_else(|| format!("`{text}` is too large"))?;
    }
    Ok(if negative { -value } else { value })
}

pub(super) fn attribute(source: &Source<'_>, name: &str, entry: &str) -> Result<usize, DataError> {
    attribute_index(name)
        .ok_or_else(|| source.error(entry, format!("`{name}` is not a stat or humour")))
}

// --- traits.toml ----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct PartialGraded {
    w: Option<u32>,
    d: Option<u32>,
    s0: Option<u32>,
    k: Option<u32>,
    m: Option<u32>,
    q: Option<u32>,
    max: Option<u8>,
    founder: Option<u32>,
    founder_q: Option<u32>,
}

fn milli_u32(source: &Source<'_>, node: &Node, entry: &str) -> Result<u32, DataError> {
    u32::try_from(source.milli_non_negative(node, entry)?)
        .map_err(|_| source.error(entry, "the value is too large"))
}

impl PartialGraded {
    fn apply(
        &mut self,
        source: &Source<'_>,
        table: &Table,
        entry: &str,
        allow_founder: bool,
    ) -> Result<(), DataError> {
        for (key, node) in table {
            let at = format!("{entry}.{key}");
            match key.as_str() {
                "w" => self.w = Some(source.unit_milli(node, &at)?),
                "d" => self.d = Some(milli_u32(source, node, &at)?),
                "s0" => self.s0 = Some(milli_u32(source, node, &at)?),
                "k" => self.k = Some(milli_u32(source, node, &at)?),
                "m" => self.m = Some(source.ppb(node, &at)?),
                "q" => self.q = Some(source.ppb(node, &at)?),
                "founder_q" => self.founder_q = Some(source.ppb(node, &at)?),
                "founder" if allow_founder => self.founder = Some(source.ppb(node, &at)?),
                "max" => {
                    let level = source.integer(node, &at)?;
                    self.max = Some(
                        u8::try_from(level)
                            .ok()
                            .filter(|level| (1..=MAX_GRADED_LEVEL).contains(level))
                            .ok_or_else(|| source.error(&at, "max must lie in 1..6"))?,
                    );
                }
                _ => return Err(source.error(&at, "unknown graded key")),
            }
        }
        Ok(())
    }

    fn finish(self, source: &Source<'_>, entry: &str) -> Result<Graded, DataError> {
        let need = |value: Option<u32>, key: &str| {
            value.ok_or_else(|| source.error(format!("{entry}.{key}"), "missing value"))
        };
        Ok(Graded {
            w: need(self.w, "w")?,
            d: need(self.d, "d")?,
            s0: need(self.s0, "s0")?,
            k: need(self.k, "k")?,
            m: need(self.m, "m")?,
            q: need(self.q, "q")?,
            max: self
                .max
                .ok_or_else(|| source.error(format!("{entry}.max"), "missing value"))?,
            founder: need(self.founder, "founder")?,
            founder_q: need(self.founder_q, "founder_q")?,
        })
    }
}

type TraitRules = (BTreeMap<String, Mendelian>, BTreeMap<String, Graded>);

pub(super) fn parse_traits(source: &Source<'_>, text: &str) -> Result<TraitRules, DataError> {
    let root = source.document(text)?;
    for key in root.keys() {
        if !["defaults", "graded", "mendelian"].contains(&key.as_str()) {
            return Err(source.error(key, "unknown section"));
        }
    }
    let mut defaults = PartialGraded::default();
    if let Some(node) = root.get("defaults") {
        let table = source.table(node, "defaults")?;
        for (key, inner) in table {
            if key != "graded" {
                return Err(source.error(format!("defaults.{key}"), "unknown section"));
            }
            defaults.apply(
                source,
                source.table(inner, "defaults.graded")?,
                "defaults.graded",
                false,
            )?;
        }
    }
    let mut graded = BTreeMap::new();
    if let Some(node) = root.get("graded") {
        for (name, trait_node) in source.table(node, "graded")? {
            let entry = format!("graded.{name}");
            let mut partial = defaults;
            partial.apply(source, source.table(trait_node, &entry)?, &entry, true)?;
            graded.insert(name.clone(), partial.finish(source, &entry)?);
        }
    }
    let mut mendelian = BTreeMap::new();
    if let Some(node) = root.get("mendelian") {
        for (name, trait_node) in source.table(node, "mendelian")? {
            if graded.contains_key(name) {
                return Err(source.error(format!("mendelian.{name}"), "a trait is also graded"));
            }
            let entry = format!("mendelian.{name}");
            mendelian.insert(
                name.clone(),
                parse_mendelian(source, source.table(trait_node, &entry)?, &entry)?,
            );
        }
    }
    Ok((mendelian, graded))
}

fn parse_mendelian(
    source: &Source<'_>,
    table: &Table,
    entry: &str,
) -> Result<Mendelian, DataError> {
    let mut mode = None;
    let mut dominance = None;
    let mut penetrance = None;
    let mut allele = None;
    let mut shows_in = ShowsIn::Both;
    for (key, node) in table {
        let at = format!("{entry}.{key}");
        match key.as_str() {
            "mode" => {
                mode = Some(match source.text(node, &at)? {
                    "ordinary" => Mode::Ordinary,
                    "x" => Mode::X,
                    "y" => Mode::Y,
                    "maternal" => Mode::Maternal,
                    other => return Err(source.error(&at, format!("unknown mode `{other}`"))),
                });
            }
            "dominance" => {
                dominance = Some(match source.text(node, &at)? {
                    "dominant" => Dominance::Dominant,
                    "recessive" => Dominance::Recessive,
                    other => return Err(source.error(&at, format!("unknown dominance `{other}`"))),
                });
            }
            "penetrance" => penetrance = Some(source.ppb(node, &at)?),
            "allele" => allele = Some(source.ppb(node, &at)?),
            "shows_in" => {
                shows_in = match source.text(node, &at)? {
                    "both" => ShowsIn::Both,
                    "women" => ShowsIn::Women,
                    "men" => ShowsIn::Men,
                    other => return Err(source.error(&at, format!("unknown shows_in `{other}`"))),
                };
            }
            _ => return Err(source.error(&at, "unknown mendelian key")),
        }
    }
    let missing = |key: &str| source.error(format!("{entry}.{key}"), "missing value");
    let mode = mode.ok_or_else(|| missing("mode"))?;
    let dominance = match (dominance, mode) {
        (Some(dominance), _) => dominance,
        (None, Mode::Y | Mode::Maternal) => Dominance::Dominant,
        (None, _) => return Err(missing("dominance")),
    };
    Ok(Mendelian {
        mode,
        dominance,
        penetrance: penetrance.ok_or_else(|| missing("penetrance"))?,
        allele: allele.ok_or_else(|| missing("allele"))?,
        shows_in,
    })
}
