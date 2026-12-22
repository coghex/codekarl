//! The real figures of the 768 start (CK-370, characters slice 8 §1): the loader and its validation.
//!
//! Two files of the scenario hold them, and **each field is read from the file that owns it**:
//!
//! - the **research file** (`ireland-768.toml`): key, name, genitive, byname, patronymic, sex, `location`, `mother_tongue`, `second_languages`
//!   and the `forced` traits. `beats`, `role` and `note` are kept and never acted on. Its prose `born`, `died`, `pop` and parent fields are
//!   **not read**. `[defaults].excluded` lists the traits no real figure is given;
//! - the **load file** (`ireland-768-load.toml`): `house`, `subhouse` (kept for L7), `house_of_birth`, `office`, the parent and spouse keys,
//!   `pop_kind`, the structured dates, the `dead_parent` entries, the `strand` entries and the `slot` entries with their members.
//!
//! A year alone means 1 January. Nothing here uses floating point: a language range is read from its digits as thousandths.
//!
//! [`FigureData::parse`] reads and checks what the two files say by themselves; [`FigureData::check_pops`] joins them to the pops of a scenario
//! (the place and the pop of each figure, dead parent and slot member). Every refusal is a named [`FigureError`].
#![deny(clippy::float_arithmetic)]

mod loader;
pub use loader::SlotMember;
#[cfg(test)]
mod tests;

use crate::{Office, Sex};
use std::collections::BTreeMap;
use toml::de::{DeTable, DeValue};

/// The pop of a place a figure joins, as the load file's `pop_kind` says: the place's first pop of that type in slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopKind {
    /// The place's first noble pop (Dún Sobhairce's is `dal_riatan`).
    Noble,
    /// The place's first clergy pop (Mayo's is `northumbrian`).
    Clergy,
}

impl PopKind {
    /// The pop type key of the economy.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Noble => "noble",
            Self::Clergy => "clergy",
        }
    }
}

/// A year of the load file with whether it is an estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Year {
    /// The calendar year; the date is its 1 January.
    pub year: u16,
    /// Whether the year is an estimate.
    pub estimated: bool,
}

/// A range of language strengths in thousandths, `low <= high`, both within 0..=1000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The lowest strength.
    pub low: u32,
    /// The highest strength.
    pub high: u32,
}

/// A real figure: the research file's fixed aspects joined to the load file's structure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    /// The key both files name the figure by.
    pub key: String,
    /// The base name.
    pub name: String,
    /// The genitive of the name, for the patronymics of its children; empty for none.
    pub genitive: String,
    /// The byname; empty for none.
    pub byname: String,
    /// The patronymic as the sources give it (`mac Fergaile`); empty for none. Kept: the shown name derives its own.
    pub patronymic: String,
    /// The sex.
    pub sex: Sex,
    /// The place the figure lives in (`location`, a location id of the scenario).
    pub location: String,
    /// The language key of the mother tongue.
    pub mother_tongue: String,
    /// The second languages, each a range rolled once at the start on the figure's own stream.
    pub second_languages: Vec<(String, Range)>,
    /// The traits the sources give: key and level.
    pub forced: Vec<(String, u8)>,
    /// The traits this figure never has: the defaults', or its own list.
    pub excluded: Vec<(String, u8)>,
    /// The life beats, kept and inert (L8).
    pub beats: Vec<String>,
    /// The role in prose, kept and inert.
    pub role: String,
    /// The note, kept and inert.
    pub note: String,
    /// The house the figure belongs to at the start; empty for none.
    pub house: String,
    /// The subhouse, kept for L7.
    pub subhouse: String,
    /// The house of birth where it differs from `house`; empty otherwise.
    pub house_of_birth: String,
    /// The office marker, if any.
    pub office: Option<Office>,
    /// The father's key (a figure or a dead parent); empty for none.
    pub father: String,
    /// The mother's key; empty for none.
    pub mother: String,
    /// The spouse's key; empty for none.
    pub spouse: String,
    /// The pop the figure joins at its place.
    pub pop_kind: PopKind,
    /// The birth.
    pub born: Year,
    /// The death year, when the load file gives one (history: the death curve runs as for anyone while the figure is alive).
    pub died: Option<Year>,
    /// The day of a death known to the day, `(year, month, day)`.
    pub died_date: Option<(u16, u8, u8)>,
    /// Died before 768 in a year nobody recorded.
    pub died_before_start: bool,
    /// Whether the figure is live on 9 October 768. Authoritative.
    pub alive_at_start: bool,
}

/// A dead father or mother the figures name that is not in the figures file: an archived character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeadParent {
    /// The key.
    pub key: String,
    /// The base name.
    pub name: String,
    /// The genitive.
    pub genitive: String,
    /// The sex.
    pub sex: Sex,
    /// The birth (the eldest named child's minus 30, estimated).
    pub born: Year,
    /// The death year; `None` when it is not recorded (archived with an **unknown** death).
    pub died: Option<u16>,
    /// The house.
    pub house: String,
    /// The pop it would have been in.
    pub pop_kind: PopKind,
    /// The place.
    pub location: String,
}

/// A known strand between two figures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthoredStrand {
    /// One end.
    pub a: String,
    /// The other.
    pub b: String,
    /// The kind (slice 6's: `friend`, `rival`, `lover`, ...).
    pub kind: String,
    /// The strength, 1..=10.
    pub strength: u8,
}

/// A court or a community: a place and the people its slot names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotData {
    /// The key.
    pub key: String,
    /// The place.
    pub location: String,
    /// The member rows, in file order.
    pub members: Vec<SlotMember>,
}

/// A house as the UI shows it (CK-375): its name, and the dynasty shown before the name where it has one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HouseName {
    /// The name (`Cenél nEógain`).
    pub name: String,
    /// The dynasty (`Uí Néill`); empty for a house with none.
    pub dynasty: String,
}

impl HouseName {
    /// The house line: `<dynasty> · <name>` where there is a dynasty, else the name alone.
    #[must_use]
    pub fn line(&self) -> String {
        if self.dynasty.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.dynasty, self.name)
        }
    }
}

/// A subhouse's name and the house it belongs to (L7 data: stored now, not shown yet).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubhouseName {
    /// The name.
    pub name: String,
    /// The house key.
    pub house: String,
}

/// The display names of the houses and subhouses (`figures/houses.toml`, CK-375), by key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Houses {
    /// The houses.
    pub houses: BTreeMap<String, HouseName>,
    /// The subhouses.
    pub subhouses: BTreeMap<String, SubhouseName>,
}

impl Houses {
    /// Reads `houses.toml`: the `[house]` table (`key = { name, dynasty }`) and the `[subhouse]` table (`key = { name, house }`). An entry
    /// with a field this reader does not know, a table it does not know, or a subhouse of a house it does not name is a refusal.
    ///
    /// # Errors
    /// The first refusal, named.
    pub fn parse(text: &str) -> Result<Self, FigureError> {
        let file = File {
            name: "houses.toml",
        };
        let document = file.document(text)?;
        if let Some(extra) = document
            .keys()
            .find(|key| !matches!(key.as_str(), "house" | "subhouse"))
        {
            return Err(file.error(extra, "an unknown table"));
        }
        let entries = |name: &str| -> Result<Vec<(&String, &Table)>, FigureError> {
            match document.get(name) {
                None => Ok(Vec::new()),
                Some(Node::Table(table)) => table
                    .iter()
                    .map(|(key, node)| match node {
                        Node::Table(inner) => Ok((key, inner)),
                        _ => Err(file.error(&format!("{name}.{key}"), "expected a table")),
                    })
                    .collect(),
                Some(_) => Err(file.error(name, "expected a table")),
            }
        };
        let mut houses = Self::default();
        for (key, table) in entries("house")? {
            let entry = format!("house.{key}");
            if let Some(extra) = table
                .keys()
                .find(|field| !matches!(field.as_str(), "name" | "dynasty"))
            {
                return Err(file.error(&entry, format!("`{extra}` is not a field of a house")));
            }
            let name = file.text(&entry, table, "name")?.to_owned();
            if name.is_empty() {
                return Err(file.error(&entry, "`name` is empty"));
            }
            let dynasty = file.optional_text(&entry, table, "dynasty")?.to_owned();
            houses
                .houses
                .insert(key.clone(), HouseName { name, dynasty });
        }
        for (key, table) in entries("subhouse")? {
            let entry = format!("subhouse.{key}");
            if let Some(extra) = table
                .keys()
                .find(|field| !matches!(field.as_str(), "name" | "house"))
            {
                return Err(file.error(&entry, format!("`{extra}` is not a field of a subhouse")));
            }
            let name = file.text(&entry, table, "name")?.to_owned();
            let house = file.text(&entry, table, "house")?.to_owned();
            if !houses.houses.contains_key(&house) {
                return Err(FigureError::UnknownKey { entry, key: house });
            }
            houses
                .subhouses
                .insert(key.clone(), SubhouseName { name, house });
        }
        Ok(houses)
    }
}

/// The place of each slot of the load file by the slot's key (`[[slot]]` `key` and `location`): where a slot is authored. A character holding a
/// slot records its key, not its place, and the character screen's spouse-place role names the slot's place (CK-375 §4).
///
/// # Errors
/// A file that is not TOML, or a slot without its key or its location.
pub fn slot_locations(load: &str) -> Result<BTreeMap<String, String>, FigureError> {
    let file = File {
        name: "ireland-768-load.toml",
    };
    let document = file.document(load)?;
    let mut out = BTreeMap::new();
    for table in file.tables(&document, "slot")? {
        let key = file.text("slot", table, "key")?.to_owned();
        let location = file
            .text(&format!("slot.{key}"), table, "location")?
            .to_owned();
        out.insert(key, location);
    }
    Ok(out)
}

/// The two files, read and joined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FigureData {
    /// The figures, in the order of the load file.
    pub figures: Vec<Figure>,
    /// The dead parents, in file order.
    pub dead_parents: Vec<DeadParent>,
    /// The known strands, in file order.
    pub strands: Vec<AuthoredStrand>,
    /// The slots, in file order.
    pub slots: Vec<SlotData>,
    /// The traits no real figure is given (the research file's `[defaults].excluded`): key and the lowest level excluded.
    pub excluded: Vec<(String, u8)>,
    /// The display names of the houses, joined by [`with_houses`](Self::with_houses); empty until then.
    pub houses: Houses,
}

/// A refusal of the loader, named (CK-370 §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FigureError {
    /// A file that is not TOML.
    Syntax {
        /// The file.
        file: String,
        /// What the parser said.
        problem: String,
    },
    /// A field that is missing, mistyped or out of range.
    Field {
        /// The file.
        file: String,
        /// The entry (`figure.niall_frossach`).
        entry: String,
        /// The problem.
        problem: String,
    },
    /// A key that two entries of one table share.
    DuplicateKey {
        /// The entry.
        entry: String,
        /// The key.
        key: String,
    },
    /// A load-file key that is not a figure or a dead parent, or (in a house) not a house or a subhouse named by `houses.toml`.
    UnknownKey {
        /// The entry that names it.
        entry: String,
        /// The key.
        key: String,
    },
    /// An office other than `ruler` and `high_cleric`.
    Office {
        /// The entry.
        entry: String,
        /// What it said.
        office: String,
    },
    /// A slot member role outside the role registry.
    Role {
        /// The entry.
        entry: String,
        /// The role.
        role: String,
    },
    /// A strand kind that is not one of slice 6's.
    StrandKind {
        /// The entry.
        entry: String,
        /// The kind.
        kind: String,
    },
    /// A father who is a woman or a mother who is a man.
    ParentSex {
        /// The child.
        entry: String,
        /// The parent named.
        parent: String,
    },
    /// A cycle in the parent keys.
    ParentCycle {
        /// A key on the cycle.
        key: String,
    },
    /// Named births of one mother less than nine months apart that are not twins.
    BirthGap {
        /// The mother.
        mother: String,
        /// The two children.
        children: [String; 2],
    },
    /// A figure, dead parent or slot whose place or pop does not exist in the scenario.
    Pop {
        /// The entry.
        entry: String,
        /// The place.
        place: String,
        /// The pop type that is missing there; empty when the place itself is.
        kind: String,
    },
    /// A trait a figure is both given and excluded.
    ForcedExcluded {
        /// The figure.
        entry: String,
        /// The trait.
        key: String,
    },
    /// A date that is not a day of the calendar (`2026-02-30`).
    Date {
        /// The entry.
        entry: String,
        /// What it said.
        value: String,
    },
    /// A death before its birth, or a living figure whose death is before the start.
    Dates {
        /// The entry.
        entry: String,
        /// The problem.
        problem: String,
    },
}

impl std::fmt::Display for FigureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax { file, problem } => write!(f, "{file}: {problem}"),
            Self::Field {
                file,
                entry,
                problem,
            } => write!(f, "{file}: {entry}: {problem}"),
            Self::DuplicateKey { entry, key } => {
                write!(f, "{entry}: the key `{key}` is used twice")
            }
            Self::UnknownKey { entry, key } => {
                write!(
                    f,
                    "{entry}: `{key}` is not a figure, a dead parent, a house or a subhouse the files name"
                )
            }
            Self::Office { entry, office } => write!(
                f,
                "{entry}: the office `{office}` is not `ruler` or `high_cleric`"
            ),
            Self::Role { entry, role } => {
                write!(f, "{entry}: the role `{role}` is not in the role registry")
            }
            Self::StrandKind { entry, kind } => {
                write!(f, "{entry}: `{kind}` is not a strand kind of slice 6")
            }
            Self::ParentSex { entry, parent } => {
                write!(f, "{entry}: the parent `{parent}` is of the wrong sex")
            }
            Self::ParentCycle { key } => write!(f, "the parent keys form a cycle through `{key}`"),
            Self::BirthGap { mother, children } => write!(
                f,
                "the children `{}` and `{}` of `{mother}` were born less than nine months apart and are not twins",
                children[0], children[1]
            ),
            Self::Pop { entry, place, kind } if kind.is_empty() => {
                write!(f, "{entry}: the place `{place}` does not exist")
            }
            Self::Pop { entry, place, kind } => {
                write!(f, "{entry}: the place `{place}` has no {kind} pop")
            }
            Self::ForcedExcluded { entry, key } => {
                write!(f, "{entry}: the trait `{key}` is both forced and excluded")
            }
            Self::Date { entry, value } => {
                write!(f, "{entry}: `{value}` is not a day of the calendar")
            }
            Self::Dates { entry, problem } => write!(f, "{entry}: {problem}"),
        }
    }
}

impl std::error::Error for FigureError {}

// ---------------------------------------------------------------------------------------------------------------------
// A small exact reader of TOML: numbers keep their digits.

/// A value of the document with its number text kept.
#[derive(Debug)]
enum Node {
    Int(String),
    Float(String),
    Text(String),
    Bool(bool),
    Array(Vec<Node>),
    Table(BTreeMap<String, Node>),
    Other,
}

fn convert(value: &DeValue<'_>) -> Node {
    match value {
        DeValue::String(text) => Node::Text(text.as_ref().to_owned()),
        DeValue::Integer(number) if number.radix() == 10 => Node::Int(number.as_str().to_owned()),
        DeValue::Float(number) => Node::Float(number.as_str().to_owned()),
        DeValue::Boolean(value) => Node::Bool(*value),
        DeValue::Array(items) => {
            Node::Array(items.iter().map(|item| convert(item.get_ref())).collect())
        }
        DeValue::Table(table) => Node::Table(convert_table(table)),
        DeValue::Integer(_) | DeValue::Datetime(_) => Node::Other,
    }
}

fn convert_table(table: &DeTable<'_>) -> BTreeMap<String, Node> {
    table
        .iter()
        .map(|(key, value)| (key.get_ref().as_ref().to_owned(), convert(value.get_ref())))
        .collect()
}

/// A file being read: its name for the errors.
struct File<'a> {
    name: &'a str,
}

type Table = BTreeMap<String, Node>;

impl File<'_> {
    fn error(&self, entry: &str, problem: impl Into<String>) -> FigureError {
        FigureError::Field {
            file: self.name.to_owned(),
            entry: entry.to_owned(),
            problem: problem.into(),
        }
    }

    fn document(&self, text: &str) -> Result<Table, FigureError> {
        let table = DeTable::parse(text).map_err(|error| FigureError::Syntax {
            file: self.name.to_owned(),
            problem: error.message().to_owned(),
        })?;
        Ok(convert_table(table.get_ref()))
    }

    /// The array of tables `key` of `table`, empty when absent.
    fn tables<'t>(&self, table: &'t Table, key: &str) -> Result<Vec<&'t Table>, FigureError> {
        match table.get(key) {
            None => Ok(Vec::new()),
            Some(Node::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Node::Table(inner) => Ok(inner),
                    _ => Err(self.error(key, "expected an array of tables")),
                })
                .collect(),
            Some(_) => Err(self.error(key, "expected an array of tables")),
        }
    }

    fn text<'t>(&self, entry: &str, table: &'t Table, key: &str) -> Result<&'t str, FigureError> {
        match table.get(key) {
            Some(Node::Text(text)) => Ok(text),
            Some(_) => Err(self.error(entry, format!("`{key}` must be a string"))),
            None => Err(self.error(entry, format!("`{key}` is missing"))),
        }
    }

    fn optional_text<'t>(
        &self,
        entry: &str,
        table: &'t Table,
        key: &str,
    ) -> Result<&'t str, FigureError> {
        match table.get(key) {
            None => Ok(""),
            Some(Node::Text(text)) => Ok(text),
            Some(_) => Err(self.error(entry, format!("`{key}` must be a string"))),
        }
    }

    fn boolean(&self, entry: &str, table: &Table, key: &str) -> Result<Option<bool>, FigureError> {
        match table.get(key) {
            None => Ok(None),
            Some(Node::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err(self.error(entry, format!("`{key}` must be true or false"))),
        }
    }

    fn year(&self, entry: &str, table: &Table, key: &str) -> Result<Option<u16>, FigureError> {
        match table.get(key) {
            None => Ok(None),
            Some(Node::Int(text)) => text
                .parse::<u16>()
                .ok()
                .filter(|year| *year >= 1)
                .map(Some)
                .ok_or_else(|| self.error(entry, format!("`{key}` is not a year"))),
            Some(_) => Err(self.error(entry, format!("`{key}` must be a year"))),
        }
    }

    fn number(&self, entry: &str, table: &Table, key: &str) -> Result<u32, FigureError> {
        match table.get(key) {
            Some(Node::Int(text)) => text
                .parse::<u32>()
                .map_err(|_| self.error(entry, format!("`{key}` is not a whole number"))),
            Some(_) => Err(self.error(entry, format!("`{key}` must be a whole number"))),
            None => Err(self.error(entry, format!("`{key}` is missing"))),
        }
    }

    fn strings(&self, entry: &str, table: &Table, key: &str) -> Result<Vec<String>, FigureError> {
        match table.get(key) {
            None => Ok(Vec::new()),
            Some(Node::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Node::Text(text) => Ok(text.clone()),
                    _ => Err(self.error(entry, format!("`{key}` must hold strings"))),
                })
                .collect(),
            Some(_) => Err(self.error(entry, format!("`{key}` must be an array of strings"))),
        }
    }

    fn sex(&self, entry: &str, table: &Table) -> Result<Sex, FigureError> {
        match self.text(entry, table, "sex")? {
            "m" => Ok(Sex::Male),
            "f" => Ok(Sex::Female),
            other => Err(self.error(entry, format!("`sex` is `m` or `f`, not `{other}`"))),
        }
    }

    fn pop_kind(&self, entry: &str, table: &Table) -> Result<PopKind, FigureError> {
        match self.text(entry, table, "pop_kind")? {
            "noble" => Ok(PopKind::Noble),
            "clergy" => Ok(PopKind::Clergy),
            other => Err(self.error(
                entry,
                format!("`pop_kind` is `noble` or `clergy`, not `{other}`"),
            )),
        }
    }
}

/// A plain decimal as thousandths, exactly: `0.95` is 950. More than three decimal places, an exponent or a sign is refused.
fn thousandths(text: &str) -> Option<u32> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let plain = !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.bytes().all(|b| b.is_ascii_digit())
        && !text.ends_with('.')
        && fraction.len() <= 3;
    if !plain {
        return None;
    }
    let mut value: u32 = 0;
    for digit in whole.bytes().chain(fraction.bytes()) {
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(digit - b'0'))?;
    }
    for _ in fraction.len()..3 {
        value = value.checked_mul(10)?;
    }
    Some(value)
}

/// The grade letters of the trait catalog: C is 1 up to SSS at 6.
fn grade(letter: &str) -> Option<u8> {
    ["C", "B", "A", "S", "SS", "SSS"]
        .iter()
        .position(|known| *known == letter)
        .and_then(|at| u8::try_from(at + 1).ok())
}

/// A trait list entry: `key` (level 1, the whole trait) or `key:GRADE` (that grade).
fn trait_entry(file: &File<'_>, entry: &str, text: &str) -> Result<(String, u8), FigureError> {
    match text.split_once(':') {
        None if !text.is_empty() => Ok((text.to_owned(), 1)),
        Some((key, letter)) if !key.is_empty() => grade(letter)
            .map(|level| (key.to_owned(), level))
            .ok_or_else(|| file.error(entry, format!("`{text}`: `{letter}` is not a grade"))),
        _ => Err(file.error(entry, format!("`{text}` is not a trait"))),
    }
}

/// The day 9 October 768, on which the game starts: a death before it is a death before the start.
const START: (u16, u8, u8) = (768, 10, 9);

/// The date of `YYYY-MM-DD`, a real day of the calendar (a month that has the day, in a leap year or not).
fn day_of(text: &str) -> Option<(u16, u8, u8)> {
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (year, month, day) = (
        year.parse::<u16>().ok()?,
        month.parse::<u8>().ok()?,
        day.parse::<u8>().ok()?,
    );
    let length = ck_sim::days_in_month(year, month).ok()?;
    (day >= 1 && day <= length).then_some((year, month, day))
}
