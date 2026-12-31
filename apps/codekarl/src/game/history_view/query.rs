//! Reading history year files, slicing subjects, and aggregating graph columns.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use sha2::{Digest, Sha256};

use crate::game::history::{MonthRecord, PlaceRecord, PopRecord, decode_year};

use super::serialize::{Labelled, first_seen, label_pops, number_ties};
use super::{
    Answer, Cache, Chart, Column, Graph, MAX_COLUMNS, NAMED_GOODS, Outcome, Range, Request, Step,
    Subject, Value, View, index_of, of_index,
};

/// The months of one year, read as rule 15 says: from the running year, from the held bytes of a year whose file may not be written
/// yet, or from its file, whose hash is checked before it is used. `None` is a gap (rule 13).
pub(super) fn year_months(
    view: &View,
    cache: &Mutex<Cache>,
    year: u16,
) -> Option<Arc<Vec<MonthRecord>>> {
    if view.running.first().is_some_and(|month| month.year == year) {
        return Some(Arc::clone(&view.running));
    }
    let hash = view
        .years
        .iter()
        .find(|(listed, _)| *listed == year)
        .map(|(_, hash)| *hash)?;
    if let Some(found) = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .years
        .get(&hash)
    {
        return Some(Arc::clone(found));
    }
    let bytes = match view.pending.iter().find(|(held, _)| *held == hash) {
        Some((_, bytes)) => bytes.as_ref().clone(),
        None => std::fs::read(
            view.saves
                .join("history")
                .join(format!("{:016x}", view.campaign))
                .join(format!("{year:04}-{}.ckhist", hex(&hash))),
        )
        .ok()?,
    };
    if Sha256::digest(&bytes).as_slice() != hash {
        return None;
    }
    let months = Arc::new(decode_year(&bytes)?);
    cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .years
        .insert(hash, Arc::clone(&months));
    Some(months)
}

pub(super) fn hex(hash: &[u8; 32]) -> String {
    use std::fmt::Write;
    hash.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The recorded months in a span, read year by year as they are asked for.
pub(super) struct Months<'a> {
    view: &'a View,
    cache: &'a Mutex<Cache>,
    years: HashMap<u16, Option<Arc<Vec<MonthRecord>>>>,
}

impl<'a> Months<'a> {
    pub(super) fn new(view: &'a View, cache: &'a Mutex<Cache>) -> Self {
        Self {
            view,
            cache,
            years: HashMap::new(),
        }
    }

    pub(super) fn get(&mut self, index: i64) -> Option<&MonthRecord> {
        let (year, month) = of_index(index);
        let (view, cache) = (self.view, self.cache);
        self.years
            .entry(year)
            .or_insert_with(|| year_months(view, cache, year))
            .as_ref()?
            .iter()
            .find(|record| record.month == month && record.year == year)
    }
}

/// The part of a month a subject's figures come from.
enum Cut<'a> {
    Places(Vec<&'a PlaceRecord>),
    Pop(&'a PopRecord),
}

fn cut<'a>(subject: &Subject, month: &'a MonthRecord) -> Option<Cut<'a>> {
    match subject {
        Subject::Global => Some(Cut::Places(month.places.iter().collect())),
        Subject::Tag(tag) => Some(Cut::Places(
            month
                .places
                .iter()
                .filter(|place| place.tag.as_deref() == Some(tag.as_str()))
                .collect(),
        )),
        Subject::Place(id) => month
            .places
            .iter()
            .find(|place| &place.id == id)
            .map(|place| Cut::Places(vec![place])),
        Subject::Pop(id) => month
            .places
            .iter()
            .flat_map(|place| place.pops.iter())
            .find(|pop| pop.id == *id)
            .map(Cut::Pop),
    }
}

/// One month's figures for a subject.
#[derive(Default)]
struct Sample {
    people: u64,
    workers: u64,
    dependents: u64,
    food_year_pm: Option<f64>,
    births: u64,
    deaths: u64,
    price: Option<f64>,
    /// Value per good, in thousandths.
    made: BTreeMap<String, f64>,
    used: BTreeMap<String, f64>,
}

/// The places' food for the year, averaged over their people; none when no place with people has a figure.
#[expect(
    clippy::cast_precision_loss,
    reason = "People and counts are far below 2^52; the figures are for drawing"
)]
pub(in crate::game) fn food_year<'a>(
    places: impl IntoIterator<Item = &'a PlaceRecord>,
) -> Option<f64> {
    let food: Vec<(f64, f64)> = places
        .into_iter()
        .filter_map(|place| {
            place
                .food_year_pm
                .map(|score| (score as f64 / 1000.0, place.people as f64))
        })
        .filter(|(_, count)| *count > 0.0)
        .collect();
    let people = food.iter().map(|(_, count)| count).sum::<f64>();
    (people > 0.0).then(|| food.iter().map(|(score, count)| score * count).sum::<f64>() / people)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "People and counts are far below 2^52; the figures are for drawing"
)]
fn sample(graph: &Graph, cut: &Cut<'_>) -> Sample {
    match cut {
        Cut::Pop(pop) => Sample {
            people: pop.people,
            workers: pop.workers,
            dependents: pop.dependents,
            food_year_pm: pop.food_year_pm.map(|value| value as f64 / 1000.0),
            births: pop.births,
            deaths: pop.deaths,
            ..Sample::default()
        },
        Cut::Places(places) => {
            let people: u64 = places.iter().map(|place| place.people).sum();
            let mut result = Sample {
                people,
                workers: places.iter().map(|place| place.workers).sum(),
                dependents: places.iter().map(|place| place.dependents).sum(),
                births: places.iter().map(|place| place.births).sum(),
                deaths: places.iter().map(|place| place.deaths).sum(),
                ..Sample::default()
            };
            // Food-for-the-year values and prices do not add: they are averaged weighted by people (rule 32).
            result.food_year_pm = food_year(places.iter().copied());
            if let Graph::Price(good) = graph {
                let priced: Vec<(f64, f64)> = places
                    .iter()
                    .filter_map(|place| {
                        place
                            .goods
                            .iter()
                            .find(|entry| &entry.id == good)
                            .map(|entry| (entry.price as f64, place.people as f64))
                    })
                    .collect();
                let weight: f64 = priced.iter().map(|(_, people)| people).sum();
                result.price = if priced.is_empty() {
                    None
                } else if weight == 0.0 {
                    Some(priced.iter().map(|(price, _)| price).sum::<f64>() / priced.len() as f64)
                } else {
                    Some(
                        priced
                            .iter()
                            .map(|(price, people)| price * people)
                            .sum::<f64>()
                            / weight,
                    )
                };
            }
            if matches!(graph, Graph::Made | Graph::Used) {
                for place in places {
                    for entry in &place.goods {
                        *result.made.entry(entry.id.clone()).or_default() +=
                            entry.produced_value as f64;
                        *result.used.entry(entry.id.clone()).or_default() +=
                            entry.used_value as f64;
                    }
                }
            }
            result
        }
    }
}

/// The chart for `request` at `view`.
#[expect(
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "One pass picks the step, reads the months and builds the columns; counts are far below 2^52"
)]
pub(in crate::game) fn graph(view: &View, cache: &Mutex<Cache>, request: &Request) -> Answer {
    let answer = |outcome| Answer {
        request: request.serial,
        revision: view.revision,
        budget: request.budget,
        outcome,
        pop: None,
    };
    let Some(last) = view.last_month() else {
        return answer(Outcome::NoRecords);
    };
    let origin = index_of(view.origin.0, view.origin.1);
    let first = match request.range {
        Range::Year => last - 11,
        Range::Years3 => last - 35,
        Range::Years10 => last - 119,
        Range::All => origin,
    };
    let budget = i64::from(request.budget.min(MAX_COLUMNS));
    let mut step = match request.range {
        Range::Year | Range::Years3 => Step::Month,
        Range::Years10 => Step::Season,
        Range::All => Step::Year,
    };
    let count = |step: Step| step.bucket(last) - step.bucket(first) + 1;
    while count(step) > budget {
        match step.larger() {
            Some(larger) => step = larger,
            None => return answer(Outcome::TooNarrow),
        }
    }
    let graph = &request.graph;
    let (first_days, whole_days) = view.first_month_days();
    let mut months = Months::new(view, cache);
    let mut raw = Vec::new();
    for bucket in step.bucket(first)..=step.bucket(last) {
        let (low, high) = step.span(bucket);
        let (low, high) = (low.max(first), high.min(last));
        let mut samples = Vec::new();
        let mut people_days = 0;
        for index in low.max(origin)..=high {
            if let Some(month) = months.get(index)
                && let Some(part) = cut(&request.subject, month)
            {
                let one = sample(graph, &part);
                let days = if index == origin {
                    first_days
                } else {
                    whole_days
                };
                people_days += u128::from(one.people) * days;
                samples.push(one);
            }
        }
        raw.push((low, high, samples, people_days));
    }
    let mut keys: Vec<String> = match graph {
        Graph::People => vec!["workers".into(), "dependents".into()],
        Graph::BirthsDeaths => vec!["births".into(), "deaths".into()],
        Graph::FoodYear => vec!["food for the year".into()],
        Graph::Price(good) => vec![good.clone()],
        Graph::Made | Graph::Used => {
            let mut totals: BTreeMap<&String, f64> = BTreeMap::new();
            for (_, _, samples, _) in &raw {
                for one in samples {
                    let by_good = if *graph == Graph::Made {
                        &one.made
                    } else {
                        &one.used
                    };
                    for (good, value) in by_good {
                        *totals.entry(good).or_default() += value;
                    }
                }
            }
            let mut ranked: Vec<(&String, f64)> = totals
                .into_iter()
                .filter(|(_, total)| *total > 0.0)
                .collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            let mut named: Vec<String> = ranked
                .iter()
                .take(NAMED_GOODS)
                .map(|(good, _)| (*good).clone())
                .collect();
            if ranked.len() > NAMED_GOODS {
                named.push("other".into());
            }
            named
        }
    };
    let columns = raw
        .into_iter()
        .map(|(low, high, samples, people_days)| {
            let n = samples.len();
            let (from, to) = (of_index(low), of_index(high.max(low)));
            if n == 0 {
                return Column {
                    from,
                    to,
                    months: 0,
                    values: Vec::new(),
                    counts: Vec::new(),
                    people: 0.0,
                };
            }
            let nf = n as f64;
            let mean = |pick: &dyn Fn(&Sample) -> f64| samples.iter().map(pick).sum::<f64>() / nf;
            let people_sum: u64 = samples.iter().map(|one| one.people).sum();
            let mut counts = Vec::new();
            let values = match graph {
                Graph::People => vec![
                    Value::Number(mean(&|one| one.workers as f64)),
                    Value::Number(mean(&|one| one.dependents as f64)),
                ],
                Graph::BirthsDeaths => {
                    counts = vec![
                        samples.iter().map(|one| one.births).sum::<u64>(),
                        samples.iter().map(|one| one.deaths).sum::<u64>(),
                    ];
                    counts
                        .iter()
                        .map(|count| {
                            if people_days == 0 {
                                Value::Undefined
                            } else {
                                // count * 12 / people summed over the months, per 1,000; a partial first month counts for its share.
                                Value::Number(
                                    (u128::from(*count) * 12_000 * whole_days) as f64
                                        / people_days as f64,
                                )
                            }
                        })
                        .collect()
                }
                Graph::FoodYear => {
                    let values: Vec<f64> =
                        samples.iter().filter_map(|one| one.food_year_pm).collect();
                    vec![if values.is_empty() {
                        Value::Undefined
                    } else {
                        Value::Number(values.iter().sum::<f64>() / values.len() as f64)
                    }]
                }
                Graph::Price(_) => {
                    let priced: Vec<f64> = samples.iter().filter_map(|one| one.price).collect();
                    vec![if priced.is_empty() {
                        Value::Undefined
                    } else {
                        Value::Number(priced.iter().sum::<f64>() / priced.len() as f64)
                    }]
                }
                Graph::Made | Graph::Used => {
                    let mut sums: BTreeMap<&str, f64> = BTreeMap::new();
                    for one in &samples {
                        let by_good = if *graph == Graph::Made {
                            &one.made
                        } else {
                            &one.used
                        };
                        for (good, value) in by_good {
                            let key = if keys.contains(good) {
                                good.as_str()
                            } else {
                                "other"
                            };
                            *sums.entry(key).or_default() += value / 1000.0;
                        }
                    }
                    keys.iter()
                        .map(|key| Value::Number(sums.get(key.as_str()).copied().unwrap_or(0.0)))
                        .collect()
                }
            };
            Column {
                from,
                to,
                months: u32::try_from(n).unwrap_or(u32::MAX),
                values,
                counts,
                people: people_sum as f64 / nf,
            }
        })
        .collect();
    let mut result = answer(Outcome::Chart(Chart {
        step,
        horizon: of_index(last),
        stacked: graph.stacked(),
        rate: graph.rate(),
        series: std::mem::take(&mut keys),
        columns,
    }));
    if let Subject::Pop(id) = &request.subject {
        result.pop = pop_label(&mut months, origin, last, *id);
    }
    result
}

/// A pop's own latest record in the history from `origin` to `last` and its label as the picker gives it at that record's month (rules
/// 23, 23a): found from the newest month back, whatever range is plotted. `None` when the pop is in no month.
pub(super) fn pop_label(
    months: &mut Months<'_>,
    origin: i64,
    last: i64,
    id: u64,
) -> Option<Labelled> {
    for index in (origin..=last).rev() {
        // A month that cannot be read has nothing to say of the pop: the search goes on to the month before it.
        let Some(month) = months.get(index) else {
            continue;
        };
        let Some(pops) = month
            .places
            .iter()
            .find(|place| place.pops.iter().any(|pop| pop.id == id))
            .map(|place| place.pops.clone())
        else {
            continue;
        };
        let mut ties = Vec::new();
        let mut rows = label_pops(&pops, &mut ties);
        let first = if ties.is_empty() {
            HashMap::new()
        } else {
            first_seen(months, origin, index, &ties)
        };
        number_ties(&mut rows, &first);
        return rows.into_iter().find(|row| row.pop.id == id);
    }
    None
}
