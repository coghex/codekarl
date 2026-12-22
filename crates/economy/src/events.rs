//! Character event data: the catalog of traits and attributes, the events, deeds, precedence and the skills (CK-363).
//!
//! Nothing here uses floating point. Every number is read from its decimal text as an exact integer: chances in parts per
//! billion, every other value in thousandths. A formula over them is evaluated by the engine as one exact rational.
#![deny(clippy::float_arithmetic)]

use crate::{
    DataError, Genetics, Peoples,
    genetics::{HUMOURS, Node, Source, Table, attribute_index},
    personality::{MANNER_PAIRS, VICE_PAIRS},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

mod connections;
mod generator;
pub use connections::*;
pub use generator::*;

/// The grade names by level: level 0 is "none", then C, B, A, S, SS and SSS.
pub const GRADE_NAMES: [&str; 7] = ["none", "C", "B", "A", "S", "SS", "SSS"];
/// The highest grade level.
pub const MAX_GRADE: u8 = 6;
/// Weight of a humour in the humour factor, in thousandths: `1 + 0.15 (humour - 5)`.
pub const HUMOUR_WEIGHT: i64 = 150;
/// The lowest humour factor, in thousandths.
pub const HUMOUR_FLOOR: i64 = 200;
/// Points of stress over the threshold that double a stress factor (the event format's fixed 1/20).
pub const STRESS_FACTOR_DIVISOR: i64 = 20;
/// The lowest and highest virtue or manner factor, in thousandths.
pub const PAIR_FACTOR_BOUNDS: [i64; 2] = [100, 3000];
/// Skill divisor of the craft factor: `(skill / 10)^2`.
pub const CRAFT_FACTOR_DIVISOR: i64 = 10;
/// The skill level of a full craft-rise chance: the chance is `rise x skill / 15`.
pub const CRAFT_RISE_DIVISOR: i64 = 15;
/// The most a yearly skill growth rate may be, in thousandths (100,000 levels a year): the loader's validated contract, so
/// that a skill's arithmetic always fits.
pub const MAX_GAIN_RATE: i64 = 100_000_000;
/// The most a focus multiplier may be, in thousandths.
pub const MAX_FOCUS: i64 = 10_000;
/// The most a fraction of home education may be (rate, age factor, scholarship speed-up), in thousandths.
pub const MAX_UNIT: i64 = 1000;
/// The mind traits slice 3 keeps as levels of the personality record.
pub const SLICE_THREE_TRAITS: [&str; 3] = ["melancholy", "rage_fits", "drunkard"];

/// What a catalog key is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A trait that passes by genetics.
    InheritedTrait,
    /// A trait of the mind, caused and lifted only by events.
    MindTrait,
    /// An attribute whose grade follows a counter.
    Deed,
    /// An attribute granted by a character moment whose grade rises on occasion.
    Craft,
    /// A church calling.
    Calling,
    /// A station.
    Station,
    /// A background.
    Background,
}

impl Kind {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "inherited_trait" => Self::InheritedTrait,
            "mind_trait" => Self::MindTrait,
            "deed" => Self::Deed,
            "craft" => Self::Craft,
            "calling" => Self::Calling,
            "station" => Self::Station,
            "background" => Self::Background,
            _ => return None,
        })
    }

    /// Whether precedence may remove an attribute of this kind.
    #[must_use]
    pub const fn removable(self) -> bool {
        matches!(self, Self::Calling | Self::Station | Self::Background)
    }
}

/// One key of the catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    /// The key's kind.
    pub kind: Kind,
    /// Whether it has grades C to SSS.
    pub graded: bool,
    /// Whether the yearly stress events move its grade.
    pub stress_moves: bool,
    /// Whether genetics also passes it.
    pub inherited: bool,
}

/// What fires an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// The birthday check.
    Yearly,
    /// A happening reported for the character.
    Happening(String),
}

/// A sex requirement of a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SexRule {
    /// Men only.
    Male,
    /// Women only.
    Female,
}

/// The conditions of an event or of a `keep_while` entry; every one that is set must hold.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per condition of the vocabulary"
)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    /// Age in whole years, low and high.
    pub age: Option<[u32; 2]>,
    /// Sex.
    pub sex: Option<SexRule>,
    /// Pop types, any of.
    pub pop_type: Vec<String>,
    /// Culture subgroups, any of.
    pub culture_group: Vec<String>,
    /// Keys the character must hold.
    pub has: Vec<String>,
    /// Keys the character must not hold.
    pub lacks: Vec<String>,
    /// Skills at or above a level (thousandths).
    pub skill_min: Vec<(String, i64)>,
    /// Vice/virtue pairs (index) at or above a value (thousandths).
    pub virtue_min: Vec<(usize, i64)>,
    /// Vice/virtue pairs at or below a value.
    pub virtue_max: Vec<(usize, i64)>,
    /// Manner pairs (index) at or above a value.
    pub manner_min: Vec<(usize, i64)>,
    /// Manner pairs at or below a value.
    pub manner_max: Vec<(usize, i64)>,
    /// Stress minus threshold at least this (thousandths).
    pub over_threshold_min: Option<i64>,
    /// Stress above the threshold.
    pub over_threshold: bool,
    /// The holds-land flag is false (`keep_while` only).
    pub lacks_land: bool,
    /// The pop's luxuries fulfilment at least this, in permille (`keep_while` only).
    pub pop_luxuries_min: Option<i64>,
    /// Graded traits at or above a level 1..=6 (epithets only, CK-365).
    pub grade_min: Vec<(String, u8)>,
    /// A shown stat (index into the genetic attributes) at most `(m, f)` in thousandths, for a man and a woman (epithets only).
    pub stat_max_by_sex: Vec<(usize, i64, i64)>,
    /// The shown weight over the rolled weight at least this, in thousandths (epithets only).
    pub weight_ratio_min: Option<i64>,
    /// Deed counters at least a value (epithets only).
    pub count_min: Vec<(String, u64)>,
    /// The character is past the age of majority (epithets only).
    pub adult: bool,
    /// Whole years since the `ruler` marker was set at the character's current location (passion moments only, CK-368).
    pub ruler_years_min: Option<u32>,
    /// Whole years since the character joined its current pop (passion moments only).
    pub years_in_pop_min: Option<u32>,
    /// The character is a member of a house with a living ruler (passion moments only).
    pub in_ruling_house: bool,
    /// Fame at least this, in thousandths (`standing_min = { fame = n }`, passion moments only).
    pub fame_min: Option<i64>,
}

/// Which way stress moves a chance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StressFactor {
    /// Multiplies the chance by the stress factor.
    Cause,
    /// Divides the chance by it.
    Lift,
}

/// One multiplier of an event's chance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Factor {
    /// `1 + 0.15 (humour - 5)`, floored at 0.2; the index is into [`HUMOURS`].
    Humour(usize),
    /// `over = 1 + max(0, stress - threshold) / 20`: cause `x over`, lift `/ over`.
    Stress(StressFactor),
    /// `1 + k x value`, clamped to 0.1..3: a vice/virtue pair and `k` (thousandths).
    Virtue {
        /// The pair's index.
        pair: usize,
        /// `k`, thousandths.
        per: i64,
    },
    /// The same for a manner pair.
    Manner {
        /// The pair's index.
        pair: usize,
        /// `k`, thousandths.
        per: i64,
    },
    /// `0.1 + skill / 20`.
    Craft(String),
    /// A table by pop type (missing = 0), thousandths.
    PopType(BTreeMap<String, i64>),
    /// A table by culture subgroup (missing = 1), thousandths.
    CultureGroup(BTreeMap<String, i64>),
    /// By the character's grade of a trait, none to SSS, thousandths.
    Grade {
        /// The trait.
        key: String,
        /// The seven values.
        by: [i64; 7],
    },
}

/// A standing value an event changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandingKind {
    /// Popularity.
    Popularity,
    /// Fame.
    Fame,
    /// Honour.
    Honour,
}

/// One effect of an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// None becomes C, otherwise one grade up, at most SSS.
    RaiseGrade(String),
    /// One grade down; C is removed.
    LowerGrade(String),
    /// C for a graded attribute; no change if held.
    Grant(String),
    /// Remove an attribute.
    Remove(String),
    /// Add to a deed counter.
    Count {
        /// The counter.
        counter: String,
        /// The amount, at least 1.
        add: u64,
    },
    /// Add stress (thousandths); a negative amount is a relief.
    Stress(i64),
    /// Change a standing value (thousandths).
    Standing {
        /// Which value.
        which: StandingKind,
        /// The change.
        add: i64,
    },
    /// The character dies of this cause.
    Die(String),
}

/// A character event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Unique key.
    pub id: String,
    /// What fires it.
    pub trigger: Trigger,
    /// Conditions.
    pub when: Conditions,
    /// Base chance in ppb.
    pub chance_ppb: u32,
    /// Chance factors, in data order.
    pub factors: Vec<Factor>,
    /// Effects, in data order.
    pub effects: Vec<Effect>,
    /// The life-log line.
    pub text: String,
}

/// A deed: its counter and the counts that give C, B, A, S, SS and SSS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deed {
    /// The attribute key.
    pub key: String,
    /// The counter its grade follows.
    pub counter: String,
    /// Thresholds, strictly increasing.
    pub thresholds: [u64; 6],
}

/// The yearly craft rise.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftRise {
    /// The base chance in ppb.
    pub rise_ppb: u32,
    /// The skill each craft rises with.
    pub skills: BTreeMap<String, String>,
}

/// A focus of education.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillRules {
    /// The skills, in the order of the data.
    pub list: Vec<String>,
    /// The aptitude stat of a skill, as an index into the genetic attribute array.
    pub aptitude: BTreeMap<String, usize>,
    /// The age from which skills grow by use.
    pub train_from: u32,
    /// Yearly growth rate (thousandths).
    pub gain_rate: i64,
    /// Yearly decay of a fully used skill.
    pub decay_used: i64,
    /// Yearly decay of an unused skill.
    pub decay_unused: i64,
    /// Spread of a character's own use around its profile.
    pub use_spread: i64,
    /// Use profiles by pop type and sex (`'m'` or `'f'`), thousandths.
    pub profiles: BTreeMap<(String, char), BTreeMap<String, i64>>,
    /// Whether focus also multiplies yearly skill use.
    pub focus_on_use: bool,
    /// Multiplier of the skills of a focus.
    pub focus_on: i64,
    /// Multiplier of the other skills.
    pub focus_off: i64,
    /// The skills of each focus.
    pub focus_skills: BTreeMap<String, Vec<String>>,
    /// Odds of each focus by pop type and sex, in key order; `balanced` is a focus with no skills.
    pub focus_odds: BTreeMap<(String, char), Vec<(String, u32)>>,
    /// Home education rate (thousandths).
    pub education_rate: i64,
    /// Age factor of home education: from this age, this factor (thousandths).
    pub age_factor: Vec<(u32, i64)>,
    /// Home education speed-up per point of scholarship (thousandths).
    pub scholarship_per_point: i64,
}

/// The loaded event data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventRules {
    /// The catalog, in key order (the "catalog order" precedence runs in).
    pub catalog: BTreeMap<String, CatalogEntry>,
    /// The words a catalog key shows as on the character screen's chips where they are not the key with `_` as a space (CK-375): `cele_de`
    /// is "Céle Dé". Every key is a key of the catalog.
    pub catalog_names: BTreeMap<String, String>,
    /// The events, in data order.
    pub events: Vec<Event>,
    /// The deeds, in key order.
    pub deeds: Vec<Deed>,
    /// The craft rise.
    pub craft_rise: CraftRise,
    /// Precedence: the conditions an attribute is kept under, in key order.
    pub keep_while: Vec<(String, Conditions)>,
    /// The catalog's keys in the order the file writes them: the order precedence scans in.
    pub catalog_order: Vec<String>,
    /// The skills.
    pub skills: SkillRules,
    /// The culture subgroup of each culture.
    pub culture_group: BTreeMap<String, String>,
}

/// What the loader checks keys against.
pub struct Registry<'a> {
    /// Culture subgroups and cultures.
    pub peoples: &'a Peoples,
    /// The genetic rules, whose trait keys must be in the catalog.
    pub genetics: &'a Genetics,
    /// Pop type keys.
    pub pop_types: &'a [&'a str],
}

/// Which condition keys a table may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Vocabulary {
    /// An event's `when`.
    Event,
    /// A `keep_while` entry (adds `lacks_land` and `pop_luxuries_min`).
    Keep,
    /// An epithet's `when` (adds `grade_min`, `stat_max_by_sex`, `weight_ratio_min`, `count_min` and `adult`).
    Epithet,
    /// A live passion moment's `when` (adds `ruler_years_min`, `years_in_pop_min`, `in_ruling_house` and `standing_min`, CK-368).
    Moment,
}

struct Parser<'a> {
    source: Source<'a>,
    registry: &'a Registry<'a>,
    catalog: BTreeMap<String, CatalogEntry>,
    skills: Vec<String>,
    counters: BTreeSet<String>,
}

fn array<'t>(source: &Source<'_>, node: &'t Node, entry: &str) -> Result<&'t [Node], DataError> {
    match node {
        Node::Array(items) => Ok(items),
        _ => Err(source.error(entry, "expected an array")),
    }
}

fn strings(source: &Source<'_>, node: &Node, entry: &str) -> Result<Vec<String>, DataError> {
    array(source, node, entry)?
        .iter()
        .map(|item| source.text(item, entry).map(str::to_owned))
        .collect()
}

fn only_keys(
    source: &Source<'_>,
    table: &Table,
    entry: &str,
    allowed: &[&str],
) -> Result<(), DataError> {
    for key in table.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(source.error(format!("{entry}.{key}"), "unknown key"));
        }
    }
    Ok(())
}

fn required<'t>(
    source: &Source<'_>,
    table: &'t Table,
    entry: &str,
    key: &str,
) -> Result<&'t Node, DataError> {
    table
        .get(key)
        .ok_or_else(|| source.error(format!("{entry}.{key}"), "missing value"))
}

fn positive_u64(source: &Source<'_>, node: &Node, entry: &str) -> Result<u64, DataError> {
    u64::try_from(source.integer(node, entry)?)
        .map_err(|_| source.error(entry, "expected a non-negative whole number"))
}

fn small_u32(source: &Source<'_>, node: &Node, entry: &str) -> Result<u32, DataError> {
    u32::try_from(source.integer(node, entry)?)
        .map_err(|_| source.error(entry, "expected a whole number in 0..4294967295"))
}

mod epithets;
mod parser;
mod rules;
pub use epithets::{Epithet, EpithetScope, EpithetTrigger};
