//! Converting history answers and available subjects into Lua [`ConfigValue`] tables.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use ck_lua::ConfigValue;

use crate::game::history::PopRecord;

use super::query::Months;
use super::{Answer, Cache, Column, GLOBAL, NO_MONTH_YET, Outcome, Value, View, index_of};

pub(super) fn text(value: &str) -> ConfigValue {
    ConfigValue::String(value.to_owned())
}

pub(super) fn int(value: impl Into<i64>) -> ConfigValue {
    ConfigValue::Integer(value.into())
}

fn table<const N: usize>(fields: [(&str, ConfigValue); N]) -> ConfigValue {
    ConfigValue::Table(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn period(month: (u16, u8)) -> [(&'static str, ConfigValue); 2] {
    [("year", int(month.0)), ("month", int(month.1))]
}

fn date_table(month: (u16, u8)) -> ConfigValue {
    table(period(month))
}

impl Answer {
    /// The table the UI gets (rule 42).
    pub(crate) fn to_value(&self) -> ConfigValue {
        let mut fields = BTreeMap::from([
            (
                "request".to_owned(),
                int(i64::try_from(self.request).unwrap_or(i64::MAX)),
            ),
            (
                "revision".to_owned(),
                int(i64::try_from(self.revision).unwrap_or(i64::MAX)),
            ),
            ("budget".to_owned(), int(self.budget)),
        ]);
        let mut add = |key: &str, value: ConfigValue| {
            fields.insert(key.to_owned(), value);
        };
        if let Some(pop) = &self.pop {
            add(
                "pop",
                table([
                    ("kind", text(&pop.pop.kind)),
                    ("culture", text(&pop.pop.culture)),
                    ("religion", text(&pop.pop.religion)),
                    ("place", text(&pop.pop.place)),
                    ("adds", text(pop.adds)),
                    ("ordinal", int(pop.ordinal)),
                ]),
            );
        }
        match &self.outcome {
            Outcome::NoRecords => add("message", text(NO_MONTH_YET)),
            Outcome::TooNarrow => add("message", text("too narrow")),
            Outcome::Chart(chart) => {
                add("step", text(chart.step.key()));
                add("horizon", date_table(chart.horizon));
                add("stacked", ConfigValue::Bool(chart.stacked));
                add("rate", ConfigValue::Bool(chart.rate));
                add(
                    "series",
                    ConfigValue::Array(chart.series.iter().map(|key| text(key)).collect()),
                );
                add(
                    "columns",
                    ConfigValue::Array(chart.columns.iter().map(Column::to_value).collect()),
                );
            }
        }
        ConfigValue::Table(fields)
    }
}

impl Column {
    fn to_value(&self) -> ConfigValue {
        let mut fields = BTreeMap::from([
            ("from".to_owned(), date_table(self.from)),
            ("to".to_owned(), date_table(self.to)),
            ("months".to_owned(), int(self.months)),
            ("record".to_owned(), ConfigValue::Bool(self.months > 0)),
        ]);
        if self.months > 0 {
            fields.insert(
                "values".to_owned(),
                ConfigValue::Array(
                    self.values
                        .iter()
                        .map(|value| match value {
                            Value::Number(number) => ConfigValue::Float(*number),
                            Value::Undefined => ConfigValue::Bool(false),
                        })
                        .collect(),
                ),
            );
            if !self.counts.is_empty() {
                fields.insert(
                    "counts".to_owned(),
                    ConfigValue::Array(
                        self.counts
                            .iter()
                            .map(|count| int(i64::try_from(*count).unwrap_or(i64::MAX)))
                            .collect(),
                    ),
                );
                fields.insert("people".to_owned(), ConfigValue::Float(self.people));
            }
        }
        ConfigValue::Table(fields)
    }
}

/// The subjects and graphs the columns offer (rules 23a, 25, 42), from the latest month that can be read.
pub(in crate::game) fn subjects(view: &View, cache: &Mutex<Cache>) -> ConfigValue {
    let mut months = Months::new(view, cache);
    let origin = index_of(view.origin.0, view.origin.1);
    let last = view.last_month();
    let latest = last.and_then(|last| {
        (origin..=last)
            .rev()
            .find(|index| months.get(*index).is_some())
    });
    let Some(latest) = latest else {
        let mut fields = BTreeMap::from([
            (
                "revision".to_owned(),
                int(i64::try_from(view.revision).unwrap_or(i64::MAX)),
            ),
            ("tags".to_owned(), ConfigValue::Array(vec![text(GLOBAL)])),
            (
                "places".to_owned(),
                table([(GLOBAL, ConfigValue::Array(Vec::new()))]),
            ),
            ("goods".to_owned(), ConfigValue::Array(Vec::new())),
            ("pops".to_owned(), ConfigValue::Table(BTreeMap::new())),
        ]);
        // Months that are due but cannot be read are not a history that has yet to begin.
        if last.is_none() {
            fields.insert("message".to_owned(), text(NO_MONTH_YET));
        }
        return ConfigValue::Table(fields);
    };
    let record = months.get(latest).cloned().expect("the month was found");
    let mut tags: BTreeSet<&str> = BTreeSet::new();
    for place in &record.places {
        if let Some(tag) = &place.tag {
            tags.insert(tag);
        }
    }
    let mut by_tag: BTreeMap<String, Vec<ConfigValue>> =
        BTreeMap::from([(GLOBAL.to_owned(), Vec::new())]);
    for place in &record.places {
        by_tag
            .entry(GLOBAL.to_owned())
            .or_default()
            .push(text(&place.id));
        if let Some(tag) = &place.tag {
            by_tag.entry(tag.clone()).or_default().push(text(&place.id));
        }
    }
    let goods = record
        .places
        .iter()
        .flat_map(|place| place.goods.iter().map(|good| good.id.clone()))
        .collect::<BTreeSet<_>>();
    let mut ties = Vec::new();
    let mut by_place = BTreeMap::new();
    for place in &record.places {
        let rows = label_pops(&place.pops, &mut ties);
        by_place.insert(place.id.clone(), rows);
    }
    let first_seen = if ties.is_empty() {
        HashMap::new()
    } else {
        first_seen(&mut months, origin, latest, &ties)
    };
    let pops = by_place
        .into_iter()
        .map(|(place, mut rows)| {
            number_ties(&mut rows, &first_seen);
            (
                place,
                ConfigValue::Array(rows.into_iter().map(Labelled::into_value).collect()),
            )
        })
        .collect();
    table([
        (
            "revision",
            int(i64::try_from(view.revision).unwrap_or(i64::MAX)),
        ),
        (
            "tags",
            ConfigValue::Array(std::iter::once(GLOBAL).chain(tags).map(text).collect()),
        ),
        (
            "places",
            ConfigValue::Table(
                by_tag
                    .into_iter()
                    .map(|(tag, places)| (tag, ConfigValue::Array(places)))
                    .collect(),
            ),
        ),
        (
            "goods",
            ConfigValue::Array(goods.iter().map(|good| text(good)).collect()),
        ),
        ("pops", ConfigValue::Table(pops)),
    ])
}

/// A pop and what its label adds to its type (rule 23a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::game) struct Labelled {
    pub(in crate::game) pop: PopRecord,
    /// `none`, `religion`, `culture` or `both`.
    pub(super) adds: &'static str,
    /// `1`, `2`... when even `adds` leaves pops alike; `0` otherwise.
    pub(super) ordinal: u32,
}

impl Labelled {
    fn into_value(self) -> ConfigValue {
        table([
            ("id", text(&format!("{:016x}", self.pop.id))),
            ("kind", text(&self.pop.kind)),
            ("culture", text(&self.pop.culture)),
            ("religion", text(&self.pop.religion)),
            ("adds", text(self.adds)),
            ("ordinal", int(self.ordinal)),
        ])
    }
}

/// Pops of one place with what tells same-type pops apart: their religion, then their culture, then both; pops still alike are
/// numbered once their first months are known (`ties` collects their ids).
pub(super) fn label_pops(pops: &[PopRecord], ties: &mut Vec<u64>) -> Vec<Labelled> {
    let mut rows: Vec<Labelled> = pops
        .iter()
        .map(|pop| Labelled {
            pop: pop.clone(),
            adds: "none",
            ordinal: 0,
        })
        .collect();
    let kinds: BTreeSet<&str> = pops.iter().map(|pop| pop.kind.as_str()).collect();
    for kind in kinds {
        let group: Vec<usize> = (0..pops.len()).filter(|i| pops[*i].kind == kind).collect();
        if group.len() < 2 {
            continue;
        }
        let distinct = |key: &dyn Fn(&PopRecord) -> (&str, &str)| {
            group
                .iter()
                .map(|i| key(&pops[*i]))
                .collect::<BTreeSet<_>>()
                .len()
                == group.len()
        };
        let adds = if distinct(&|pop| (pop.religion.as_str(), "")) {
            "religion"
        } else if distinct(&|pop| (pop.culture.as_str(), "")) {
            "culture"
        } else {
            "both"
        };
        for i in &group {
            rows[*i].adds = adds;
        }
        if !distinct(&|pop| (pop.religion.as_str(), pop.culture.as_str())) {
            for i in &group {
                let alike = group.iter().filter(|j| {
                    pops[**j].religion == pops[*i].religion && pops[**j].culture == pops[*i].culture
                });
                if alike.count() > 1 {
                    rows[*i].ordinal = 1;
                    ties.push(pops[*i].id);
                }
            }
        }
    }
    rows
}

/// Numbers the pops that are still alike by first appearance, then by id (rule 23a).
pub(super) fn number_ties(rows: &mut [Labelled], first_seen: &HashMap<u64, i64>) {
    let marked: Vec<usize> = (0..rows.len()).filter(|i| rows[*i].ordinal > 0).collect();
    for i in &marked {
        let mut alike: Vec<usize> = marked
            .iter()
            .copied()
            .filter(|j| {
                rows[*j].pop.kind == rows[*i].pop.kind
                    && rows[*j].pop.religion == rows[*i].pop.religion
                    && rows[*j].pop.culture == rows[*i].pop.culture
            })
            .collect();
        alike.sort_by_key(|j| {
            (
                first_seen
                    .get(&rows[*j].pop.id)
                    .copied()
                    .unwrap_or(i64::MAX),
                rows[*j].pop.id,
            )
        });
        let position = alike.iter().position(|j| j == i).unwrap_or(0);
        rows[*i].ordinal = u32::try_from(position + 1).unwrap_or(u32::MAX);
    }
}

/// The first readable month each of `ids` appears in, looking from the history's origin and stopping once all are found.
pub(super) fn first_seen(
    months: &mut Months<'_>,
    origin: i64,
    latest: i64,
    ids: &[u64],
) -> HashMap<u64, i64> {
    let mut found = HashMap::new();
    for index in origin..=latest {
        let Some(month) = months.get(index) else {
            continue;
        };
        for pop in month.places.iter().flat_map(|place| place.pops.iter()) {
            if ids.contains(&pop.id) {
                found.entry(pop.id).or_insert(index);
            }
        }
        if found.len() == ids.len() {
            break;
        }
    }
    found
}
