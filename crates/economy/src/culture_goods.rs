//! Cultural taste demand calculations. All quantities here are integer and deterministic.

use rayon::prelude::*;

/// Starting cultural demand and per-place market parameters.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Parameters {
    /// Trial fraction at full wealth, per mille.
    pub trial_pm: u16,
    /// Annual movement toward the used/wanted ratio, per mille.
    pub drift_pm: u16,
    /// Minimum taste factor, per mille.
    pub floor_pm: u16,
    /// Maximum taste factor, per mille.
    pub ceiling_pm: u16,
    /// Consecutive absent days before a market member leaves.
    pub expiry_days: u16,
}
impl Default for Parameters {
    fn default() -> Self {
        Self {
            trial_pm: 100,
            drift_pm: 100,
            floor_pm: 250,
            ceiling_pm: 2000,
            expiry_days: 365,
        }
    }
}

/// An eligible profile row, in canonical good order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileRow {
    /// Authored profile share in per-mille.
    pub share_pm: u16,
    /// Cultural weight in per-mille.
    pub factor_pm: u16,
    /// Whether this culture knows the good.
    pub known: bool,
    /// Whether the unknown good is present at the place.
    pub present: bool,
}

/// Assemble a profile in authored good order, using a culture's saved knowledge and local presence.
#[must_use]
pub fn profile_rows(
    rules: &crate::Rules,
    profile: &std::collections::BTreeMap<String, u16>,
    culture: &[CultureGood],
    present: &[bool],
) -> Option<Vec<ProfileRow>> {
    if culture.len() != rules.goods.len() || present.len() != rules.goods.len() {
        return None;
    }
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        return None;
    }
    Some(
        rules
            .goods
            .iter()
            .enumerate()
            .map(|(index, good)| ProfileRow {
                share_pm: profile.get(&good.id).copied().unwrap_or(0),
                factor_pm: culture[index].factor_pm,
                known: culture[index].known,
                present: present[index],
            })
            .collect(),
    )
}

/// Convert a nominal group target into thousandths of a good unit, rounding down once.
#[must_use]
pub fn wanted_thousandths(group_total: u128, share_ppm: u128, unit_value: u64) -> Option<u128> {
    if share_ppm > 1_000_000 || unit_value == 0 {
        return None;
    }
    group_total
        .checked_mul(share_ppm)?
        .checked_mul(1000)?
        .checked_div(1_000_000_u128.checked_mul(u128::from(unit_value))?)
}

/// Convert realised kcal of one good, including pantry draws, to thousandths of its unit.
#[must_use]
pub fn food_used_thousandths(kcal: u128, unit_kcal: u64) -> Option<u128> {
    kcal.checked_mul(1000)?.checked_div(u128::from(unit_kcal))
}

/// Split an integer total by weights, distributing remainder in input order on ties.
fn split(total: u128, weights: &[u128]) -> Option<Vec<u128>> {
    let sum = weights.iter().try_fold(0_u128, |a, b| a.checked_add(*b))?;
    let mut result = vec![0; weights.len()];
    if sum == 0 {
        return Some(result);
    }
    let mut remainders = Vec::with_capacity(weights.len());
    let mut used = 0_u128;
    for (index, weight) in weights.iter().enumerate() {
        let scaled = total.checked_mul(*weight)?;
        result[index] = scaled / sum;
        used = used.checked_add(result[index])?;
        remainders.push((index, scaled % sum));
    }
    remainders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for &(index, _) in remainders
        .iter()
        .take(usize::try_from(total.checked_sub(used)?).ok()?)
    {
        result[index] += 1;
    }
    Some(result)
}

/// Known shares in parts per million; unknown goods have zero share.
#[must_use]
pub fn known_shares(rows: &[ProfileRow]) -> Option<Vec<u128>> {
    let weights: Vec<u128> = rows
        .iter()
        .map(|row| {
            if row.known {
                u128::from(row.share_pm) * u128::from(row.factor_pm)
            } else {
                0
            }
        })
        .collect();
    split(1_000_000, &weights)
}

/// Trial carve-outs and known allocations in whole kcal or whole comfort points.
#[must_use]
pub fn targets(
    total: u128,
    rows: &[ProfileRow],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    if trial_pm > 1000 || wealth_pm > 1000 {
        return None;
    }
    let weights: Vec<u128> = rows
        .iter()
        .map(|row| {
            if row.known {
                u128::from(row.share_pm) * u128::from(row.factor_pm)
            } else if row.present {
                u128::from(row.share_pm) * 1000
            } else {
                0
            }
        })
        .collect();
    let denominator = weights.iter().try_fold(0_u128, |a, b| a.checked_add(*b))?;
    let mut result = vec![0; rows.len()];
    if denominator == 0 {
        return Some(result);
    }
    let mut trials = 0_u128;
    for (index, row) in rows.iter().enumerate() {
        if !row.known && row.present {
            let numerator = total
                .checked_mul(weights[index])?
                .checked_mul(u128::from(trial_pm))?
                .checked_mul(u128::from(wealth_pm))?;
            result[index] = numerator / denominator.checked_mul(1_000_000)?;
            trials = trials.checked_add(result[index])?;
        }
    }
    let shares = known_shares(rows)?;
    let allocated = split(total.checked_sub(trials)?, &shares)?;
    for (value, known) in result.iter_mut().zip(allocated) {
        *value = value.checked_add(known)?;
    }
    Some(result)
}

/// Accrue one group's daily nominal known-good targets, in thousandths of good units.
/// Trials are floored to group units first; known targets retain their fractional share
/// until the one conversion to thousandths of a good unit.
#[must_use]
pub fn daily_known_wanted(
    total: u128,
    rows: &[ProfileRow],
    unit_values: &[u64],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    daily_known_wanted_exact(
        &ck_sim::exact_ratio::ExactRatio::from(total),
        rows,
        unit_values,
        trial_pm,
        wealth_pm,
    )
}

/// Exact variant for fractional daily group totals such as cohort food burn.
#[must_use]
pub fn daily_known_wanted_exact(
    total: &ck_sim::exact_ratio::ExactRatio,
    rows: &[ProfileRow],
    unit_values: &[u64],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    daily_known_wanted_quantized(total, rows, unit_values, trial_pm, wealth_pm, 1)
}

/// Exact daily targets with trial rounding to a whole group unit of `quantum` input units.
#[must_use]
pub fn daily_known_wanted_quantized(
    total: &ck_sim::exact_ratio::ExactRatio,
    rows: &[ProfileRow],
    unit_values: &[u64],
    trial_pm: u16,
    wealth_pm: u16,
    quantum: u64,
) -> Option<Vec<u128>> {
    use num_bigint::BigInt;
    if unit_values.len() != rows.len() {
        return None;
    }
    let values = exact_group_targets(total, rows, trial_pm, wealth_pm, quantum)?;
    rows.iter()
        .zip(values)
        .zip(unit_values)
        .map(|((row, value), &unit)| {
            if !row.known || value == ck_sim::exact_ratio::ExactRatio::ZERO {
                return Some(0);
            }
            if unit == 0 {
                return None;
            }
            u128::try_from(
                (value * BigInt::from(1000) / BigInt::from(unit))
                    .floor()
                    .to_integer(),
            )
            .ok()
        })
        .collect()
}

/// Split an exact group total, rounding trials to the specified group-unit quantum.
/// Known-good targets and any fractional remainder stay exact.
#[must_use]
pub fn exact_group_targets(
    total: &ck_sim::exact_ratio::ExactRatio,
    rows: &[ProfileRow],
    trial_pm: u16,
    wealth_pm: u16,
    quantum: u64,
) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let zero = ExactRatio::ZERO;
    if total < &zero || trial_pm > 1000 || wealth_pm > 1000 || quantum == 0 {
        return None;
    }
    let weights: Vec<u128> = rows
        .iter()
        .map(|row| {
            if row.known {
                u128::from(row.share_pm) * u128::from(row.factor_pm)
            } else if row.present {
                u128::from(row.share_pm) * 1000
            } else {
                0
            }
        })
        .collect();
    let denominator = weights
        .iter()
        .try_fold(0_u128, |sum, weight| sum.checked_add(*weight))?;
    if denominator == 0 {
        return Some(vec![zero; rows.len()]);
    }
    let mut trial_sum = BigInt::from(0);
    let mut result = vec![zero.clone(); rows.len()];
    for (index, (row, weight)) in rows.iter().zip(weights).enumerate() {
        if !row.known && row.present {
            let scaled =
                total * BigInt::from(weight) * BigInt::from(trial_pm) * BigInt::from(wealth_pm)
                    / BigInt::from(denominator.checked_mul(1_000_000)?);
            let trial =
                (scaled / BigInt::from(quantum)).floor().to_integer() * BigInt::from(quantum);
            trial_sum += &trial;
            result[index] = ExactRatio::from_integer(trial);
        }
    }
    let remainder = total - trial_sum;
    if remainder < zero {
        return None;
    }
    let shares = known_shares(rows)?;
    for (index, (row, share)) in rows.iter().zip(shares).enumerate() {
        if row.known {
            result[index] = &remainder * BigInt::from(share) / BigInt::from(1_000_000);
        }
    }
    Some(result)
}

/// Accrue the nominal food and comfort targets of all resident pops for one day.
/// A failure leaves the saved history unchanged.
#[must_use]
pub fn accrue_daily_wanted(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    now: u64,
) -> Option<()> {
    use std::collections::BTreeMap;
    // Every contribution is nonnegative and all failures in this pass are None.
    // Per-place sums can therefore be joined in place order without changing
    // success, overflow, or the transactional update of the cultural totals.
    let parts: Vec<_> = state
        .places
        .par_iter()
        .enumerate()
        .map(|(place_index, place)| daily_wanted_for_place(rules, state, place_index, place, now))
        .collect();
    let mut additions = BTreeMap::<(String, usize), u128>::new();
    for part in parts {
        for (key, amount) in part? {
            let total = additions.entry(key).or_default();
            *total = total.checked_add(amount)?;
        }
    }
    let mut next = state.culture_goods.clone();
    for ((culture, index), amount) in additions {
        next.get_mut(&culture)?.get_mut(index)?.add_wanted(amount)?;
    }
    state.culture_goods = next;
    Some(())
}

fn daily_wanted_for_place(
    rules: &crate::Rules,
    state: &crate::EconomyState,
    place_index: usize,
    place: &crate::PlaceState,
    now: u64,
) -> Option<std::collections::BTreeMap<(String, usize), u128>> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    use std::collections::BTreeMap;
    let mut additions = BTreeMap::<(String, usize), u128>::new();
    let (mut present, mut wanted) = crate::good_market::resident_signals(rules, place)?;
    crate::good_market::visitor_signals(state, place_index, now, &mut present, &mut wanted)?;
    for (pop_index, pop) in place.pops.iter().enumerate() {
        let culture = state.culture_goods.get(&pop.culture)?;
        let wealth = 500_u16.checked_add(pop.consumption.luxuries_pm / 2)?;
        let profile = rules.diet_profiles.get(&pop.kind)?;
        let weights = crate::diet_classes::profile_weights(rules, profile)?;
        let knowledge = culture
            .iter()
            .zip(&present)
            .map(|(good, &present)| crate::diet_classes::Knowledge {
                known: good.known,
                present,
                factor_pm: good.factor_pm,
            })
            .collect::<Vec<_>>();
        let burn = crate::food_energy::household_burn(rules, place, pop_index)?.total;
        let food_units: Vec<u64> = rules.goods.iter().map(|good| good.kcal).collect();
        let targets = crate::diet_classes::group_targets(
            u128::from(burn),
            &weights,
            &knowledge,
            rules.goods_foundation.trial_pm,
            wealth,
        )?;
        let food =
            crate::diet_classes::known_wanted_milli(&weights, &knowledge, &food_units, &targets)?;
        let kind = rules.pop_types.iter().find(|kind| kind.id == pop.kind)?;
        let people = u128::from(pop.workers.checked_add(pop.dependents)?);
        let profiles = rules.comfort_profiles.get(&pop.kind)?;
        let mut groups = vec![food];
        for (name, expectation, unit) in [
            ("niceties", kind.niceties_expectation_pm, 1_u8),
            ("luxuries", kind.luxuries_expectation_pm, 2_u8),
        ] {
            let profile = profiles.get(name)?;
            let rows = crate::comfort_groups::comfort_rows(rules, profile, culture, &present)?;
            let amount = ExactRatio::new(
                BigInt::from(people) * BigInt::from(100) * BigInt::from(expectation),
                BigInt::from(1000),
            );
            let mut unit_values: Vec<u64> = rules
                .goods
                .iter()
                .map(|good| {
                    u64::from(if unit == 1 {
                        good.niceties_centi
                    } else {
                        good.luxuries_centi
                    })
                })
                .collect();
            unit_values.resize(rows.len(), 1);
            let mut wanted = daily_known_wanted_quantized(
                &amount,
                &rows,
                &unit_values,
                rules.goods_foundation.trial_pm,
                wealth,
                100,
            )?;
            // The want of a class is counted to none of its members (CK-729).
            wanted.truncate(rules.goods.len());
            groups.push(wanted);
        }
        for group in groups {
            for (index, amount) in group.into_iter().enumerate() {
                if amount > 0 {
                    let value = additions.entry((pop.culture.clone(), index)).or_default();
                    *value = value.checked_add(amount)?;
                }
            }
        }
    }
    Some(additions)
}

/// Data defaults inherited from a superculture and augmented by a culture.
#[derive(Clone, Debug, Default, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// Goods known to this level.
    #[serde(default)]
    pub known: Vec<String>,
    /// Demand factor overrides by good.
    #[serde(default)]
    pub factor: std::collections::BTreeMap<String, u16>,
    /// The historical AD year a good known at the start reached the culture (CK-463), by good.
    #[serde(default)]
    pub arrival: std::collections::BTreeMap<String, u16>,
}

/// When a good reached a culture: before the calendar starts, or in an AD year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalTime {
    /// Known from prehistory (shown ">0 BC").
    Prehistoric,
    /// An AD year.
    Year(u16),
}

/// What gave a good its arrival date (CK-463 section 1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalSource {
    /// Known at the opening, prehistoric.
    Start,
    /// Known at the opening, with a historical year from the data.
    StartByData,
    /// First contact; not yet adopted.
    Introduced,
    /// Adopted when its progress bar filled.
    AdoptedByUse,
    /// Adopted by an event.
    AdoptedByEvent,
}

/// A good's saved arrival: one date and its source, kept together (CK-463 owner r172).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// The date.
    pub time: ArrivalTime,
    /// What set it.
    pub source: ArrivalSource,
}

/// What a January comparison did to a good's taste factor, after clamping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The factor rose.
    Rose,
    /// The factor fell.
    Fell,
    /// The factor did not move.
    Unchanged,
}

/// The last January comparison of a culture's use and want of one good (CK-463 section 1.7), saved before the reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// The good's share of the culture's value-weighted use across its profiles, in parts per million.
    pub use_ppm: u32,
    /// The good's share of the culture's value-weighted want, in parts per million.
    pub want_ppm: u32,
    /// The year the comparison was made.
    pub year: u16,
    /// What it did to the factor.
    pub outcome: Outcome,
}

/// The population a culture's learning checks count, saved on each 1st of a month (CK-463 section 1.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CultureSample {
    /// People in the culture at the sample.
    pub people: u64,
    /// The sample's year.
    pub year: u16,
    /// The sample's month, 1 to 12; 0 for the opening's sample before any month.
    pub month: u8,
}

impl ck_sim::Canonical for CultureSample {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.people.encode(out)?;
        self.year.encode(out)?;
        self.month.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            people: u64::decode(input)?,
            year: u16::decode(input)?,
            month: u8::decode(input)?,
        })
    }
}

impl ck_sim::Canonical for Arrival {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        match self.time {
            ArrivalTime::Prehistoric => 0_u8.encode(out)?,
            ArrivalTime::Year(year) => {
                1_u8.encode(out)?;
                year.encode(out)?;
            }
        }
        match self.source {
            ArrivalSource::Start => 0_u8,
            ArrivalSource::StartByData => 1,
            ArrivalSource::Introduced => 2,
            ArrivalSource::AdoptedByUse => 3,
            ArrivalSource::AdoptedByEvent => 4,
        }
        .encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let time = match u8::decode(input)? {
            0 => ArrivalTime::Prehistoric,
            1 => ArrivalTime::Year(u16::decode(input)?),
            tag => {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "ArrivalTime",
                    tag,
                });
            }
        };
        let source = match u8::decode(input)? {
            0 => ArrivalSource::Start,
            1 => ArrivalSource::StartByData,
            2 => ArrivalSource::Introduced,
            3 => ArrivalSource::AdoptedByUse,
            4 => ArrivalSource::AdoptedByEvent,
            tag => {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "ArrivalSource",
                    tag,
                });
            }
        };
        Ok(Self { time, source })
    }
}

impl ck_sim::Canonical for Comparison {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.use_ppm.encode(out)?;
        self.want_ppm.encode(out)?;
        self.year.encode(out)?;
        match self.outcome {
            Outcome::Rose => 0_u8,
            Outcome::Fell => 1,
            Outcome::Unchanged => 2,
        }
        .encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            use_ppm: u32::decode(input)?,
            want_ppm: u32::decode(input)?,
            year: u16::decode(input)?,
            outcome: match u8::decode(input)? {
                0 => Outcome::Rose,
                1 => Outcome::Fell,
                2 => Outcome::Unchanged,
                tag => return Err(ck_sim::CanonicalError::BadTag { ty: "Outcome", tag }),
            },
        })
    }
}

/// Saved annual history and taste for one culture and good, in thousandths of a unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CultureGood {
    /// Knowledge is permanent after adoption.
    pub known: bool,
    /// Demand weight in whole per-mille.
    pub factor_pm: u16,
    /// Used units, in thousandths, during the current year.
    pub used_year: u128,
    /// Nominal wanted units, in thousandths, during the current year.
    pub wanted_year: u128,
    /// When the good first reached the culture, and what set that date; none if it never has (CK-463).
    pub arrival: Option<Arrival>,
    /// The last January comparison of use against want, kept across years it could not be made.
    pub comparison: Option<Comparison>,
    /// The latest January this good could not be compared, if any since its last comparison.
    pub skipped_year: Option<u16>,
}

impl CultureGood {
    /// First contact (CK-463 section 1.2): the first time the culture meets the good, its arrival becomes `year`, introduced.
    /// Every later contact leaves it alone.
    pub fn contact(&mut self, year: u16) {
        if self.arrival.is_none() {
            self.arrival = Some(Arrival {
                time: ArrivalTime::Year(year),
                source: ArrivalSource::Introduced,
            });
        }
    }

    /// Mark a good known through an event or technology (CK-463 section 1.4): a good not yet adopted takes `year` and the source
    /// adopted by event; a good already adopted keeps its date and source.
    pub fn introduce(&mut self, year: u16) {
        if !self.known {
            self.known = true;
            self.arrival = Some(Arrival {
                time: ArrivalTime::Year(year),
                source: ArrivalSource::AdoptedByEvent,
            });
        }
    }

    /// Credit use in thousandths of a good unit. Any use is first contact, functional use included (CK-463 section 1.2).
    ///
    /// # Errors
    /// Returns `None` if the saved annual total would overflow.
    #[must_use]
    pub fn add_used(&mut self, units_milli: u128, year: u16) -> Option<()> {
        self.used_year = self.used_year.checked_add(units_milli)?;
        if units_milli > 0 {
            self.contact(year);
        }
        Some(())
    }

    /// Add a nominal target in thousandths of a good unit.
    #[must_use]
    pub fn add_wanted(&mut self, units_milli: u128) -> Option<()> {
        self.wanted_year = self.wanted_year.checked_add(units_milli)?;
        Some(())
    }
}

impl ck_sim::Canonical for CultureGood {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.known.encode(out)?;
        self.factor_pm.encode(out)?;
        self.used_year.encode(out)?;
        self.wanted_year.encode(out)?;
        self.arrival.encode(out)?;
        self.comparison.encode(out)?;
        self.skipped_year.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            known: bool::decode(input)?,
            factor_pm: u16::decode(input)?,
            used_year: u128::decode(input)?,
            wanted_year: u128::decode(input)?,
            arrival: Option::decode(input)?,
            comparison: Option::decode(input)?,
            skipped_year: Option::decode(input)?,
        })
    }
}

/// Apply the superculture defaults, then the culture's additions and factor overrides.
#[must_use]
pub fn opening(goods: &[String], parent: &Defaults, local: &Defaults) -> Vec<CultureGood> {
    goods
        .iter()
        .map(|id| {
            let known = parent.known.contains(id) || local.known.contains(id);
            let dated = local.arrival.get(id).or_else(|| parent.arrival.get(id));
            CultureGood {
                known,
                factor_pm: local
                    .factor
                    .get(id)
                    .or_else(|| parent.factor.get(id))
                    .copied()
                    .unwrap_or(1000),
                used_year: 0,
                wanted_year: 0,
                // A good known at the start is prehistoric unless the data gives it an AD year (CK-463 section 1.5).
                arrival: known.then_some(match dated {
                    Some(year) => Arrival {
                        time: ArrivalTime::Year(*year),
                        source: ArrivalSource::StartByData,
                    },
                    None => Arrival {
                        time: ArrivalTime::Prehistoric,
                        source: ArrivalSource::Start,
                    },
                }),
                comparison: None,
                skipped_year: None,
            }
        })
        .collect()
}

/// The dateless form of [`advance`] the history tests use: the people given are the sample, in the year 0, and `january` picks the
/// month.
#[cfg(test)]
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The monthly update needs the culture, good data and habit limits together."
)]
pub fn advance_for_tests(
    entries: &mut [CultureGood],
    people: u64,
    learn_pm: &[u16],
    prices: &[u64],
    january: bool,
    drift_pm: u16,
    floor: u16,
    ceiling: u16,
) -> Option<()> {
    let mut sample = CultureSample::default();
    advance(
        entries,
        &mut sample,
        people,
        (0, if january { 1 } else { 2 }),
        learn_pm,
        prices,
        drift_pm,
        floor,
        ceiling,
    )
}

/// Monthly learning and, on 1 January, the annual taste update followed by reset (CK-463 section 1.6 and 1.7).
///
/// On each 1st the culture's population is counted afresh and the new sample replaces the saved one first; the adoption check then
/// uses it, and on 1 January the taste update and the reset follow. `date` is the year and the month. The given prices and
/// learning rates are in the same good order as `entries`.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The monthly update needs the culture, good data and habit limits together."
)]
pub fn advance(
    entries: &mut [CultureGood],
    sample: &mut CultureSample,
    people_now: u64,
    date: (u16, u8),
    learn_pm: &[u16],
    prices: &[u64],
    drift_pm: u16,
    floor: u16,
    ceiling: u16,
) -> Option<()> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let (year, month) = date;
    let january = month == 1;
    if entries.len() != prices.len()
        || entries.len() != learn_pm.len()
        || learn_pm.contains(&0)
        || drift_pm > 1000
        || floor > ceiling
    {
        return None;
    }
    *sample = CultureSample {
        people: people_now,
        year,
        month,
    };
    let people = sample.people;
    let known_before: Vec<bool> = entries.iter().map(|entry| entry.known).collect();
    for (entry, rate) in entries.iter_mut().zip(learn_pm) {
        let target = (u128::from(people) * u128::from(*rate)).div_ceil(1000);
        if !entry.known
            && people > 0
            && entry.used_year > 0
            && entry.used_year >= target.checked_mul(1000)?
        {
            entry.known = true;
            // Adoption overwrites the introduction's date (owner r172).
            entry.arrival = Some(Arrival {
                time: ArrivalTime::Year(year),
                source: ArrivalSource::AdoptedByUse,
            });
        }
    }
    if !january {
        return Some(());
    }
    let mut used = BigInt::from(0);
    let mut wanted = BigInt::from(0);
    for ((entry, price), known) in entries.iter().zip(prices).zip(&known_before) {
        if *known && entry.wanted_year > 0 {
            used += BigInt::from(entry.used_year) * BigInt::from(*price);
            wanted += BigInt::from(entry.wanted_year) * BigInt::from(*price);
        }
    }
    let comparable = used != BigInt::from(0) && wanted != BigInt::from(0);
    for ((entry, price), known) in entries.iter_mut().zip(prices).zip(&known_before) {
        if !comparable || !*known || entry.wanted_year == 0 {
            // Not compared this year: its last comparison, if any, stays and the skipped year is saved (CK-463 section 1.7).
            entry.skipped_year = Some(year);
            continue;
        }
        let ratio = ExactRatio::new(
            BigInt::from(entry.used_year) * BigInt::from(*price) * &wanted,
            &used * BigInt::from(entry.wanted_year) * BigInt::from(*price),
        );
        let factor = ExactRatio::from(entry.factor_pm);
        let next = &factor
            + (&factor * ratio - &factor) * ExactRatio::from_signed(i128::from(drift_pm), 1000);
        let bounded = next
            .round()
            .to_integer()
            .clamp(BigInt::from(floor), BigInt::from(ceiling));
        let bounded = u16::try_from(bounded).ok()?;
        let share = |amount: u128, total: &BigInt| -> Option<u32> {
            let scaled = BigInt::from(amount) * BigInt::from(*price) * BigInt::from(1_000_000);
            u32::try_from((scaled * 2 + total) / (total * 2)).ok()
        };
        entry.comparison = Some(Comparison {
            use_ppm: share(entry.used_year, &used)?,
            want_ppm: share(entry.wanted_year, &wanted)?,
            year,
            outcome: match bounded.cmp(&entry.factor_pm) {
                std::cmp::Ordering::Greater => Outcome::Rose,
                std::cmp::Ordering::Less => Outcome::Fell,
                std::cmp::Ordering::Equal => Outcome::Unchanged,
            },
        });
        entry.skipped_year = None;
        entry.factor_pm = bounded;
    }
    for entry in entries {
        entry.used_year = 0;
        entry.wanted_year = 0;
    }
    Some(())
}

/// One food order target after the trial carve-out, in canonical good order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodRow {
    /// Nominal target in kcal.
    pub target_kcal: u128,
    /// Kcal already held for this good.
    pub held_kcal: u128,
    /// Whole kcal in one unit of this good.
    pub unit_kcal: u64,
    /// Known-good share in parts per million; zero for trials.
    pub share_ppm: u32,
    /// Whether this is an unknown present good under trial.
    pub trial: bool,
}

/// Convert a food group: preserve the accepted per-good ceiling unless it has a trial row.
#[must_use]
pub fn food_orders(room: u128, rows: &[FoodRow]) -> Option<Vec<u128>> {
    if rows.iter().any(|row| row.trial) {
        return joint_food_orders(room, rows);
    }
    rows.iter()
        .map(|row| {
            let kcal = u128::from(row.unit_kcal);
            if kcal == 0 {
                return None;
            }
            Some(row.target_kcal.saturating_sub(row.held_kcal).div_ceil(kcal))
        })
        .collect()
}

/// Joint whole-unit conversion for a food group with at least one trial row.
#[must_use]
pub fn joint_food_orders(room: u128, rows: &[FoodRow]) -> Option<Vec<u128>> {
    if rows
        .iter()
        .any(|row| row.unit_kcal == 0 || row.share_ppm > 1_000_000)
    {
        return None;
    }
    let mut left = room;
    let mut orders = vec![0; rows.len()];
    for (index, row) in rows.iter().enumerate().filter(|(_, row)| row.trial) {
        let shortfall = row.target_kcal.saturating_sub(row.held_kcal);
        if shortfall == 0 {
            continue;
        }
        let kcal = u128::from(row.unit_kcal);
        let units = shortfall.div_ceil(kcal).min(left / kcal);
        orders[index] = units;
        left -= units * kcal;
    }
    let known_room = left;
    for (index, row) in rows.iter().enumerate().filter(|(_, row)| !row.trial) {
        let kcal = u128::from(row.unit_kcal);
        let shortfall = row.target_kcal.saturating_sub(row.held_kcal);
        let allocation = known_room.checked_mul(u128::from(row.share_ppm))? / 1_000_000;
        let units = shortfall.min(allocation) / kcal;
        orders[index] = units;
        left = left.checked_sub(units.checked_mul(kcal)?)?;
    }
    loop {
        let mut candidates = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.trial && u128::from(row.unit_kcal) <= left)
            .filter_map(|(index, row)| {
                let filled = orders[index].checked_mul(u128::from(row.unit_kcal))?;
                let unmet = row
                    .target_kcal
                    .saturating_sub(row.held_kcal)
                    .saturating_sub(filled);
                (unmet > 0).then_some((index, unmet))
            })
            .collect::<Vec<_>>();
        candidates.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let Some(&(index, unmet)) = candidates.first() else {
            break;
        };
        let unit = u128::from(rows[index].unit_kcal);
        let tied = candidates
            .iter()
            .take_while(|candidate| candidate.1 == unmet)
            .count();
        if tied > 1
            && candidates[..tied]
                .iter()
                .all(|(i, _)| u128::from(rows[*i].unit_kcal) == unit)
        {
            let lower = candidates.get(tied).map_or(0, |candidate| candidate.1);
            let rounds = ((unmet - lower) / unit).min(left / unit / u128::try_from(tied).ok()?);
            if rounds > 0 {
                for (i, _) in &candidates[..tied] {
                    orders[*i] = orders[*i].checked_add(rounds)?;
                }
                left -= rounds * unit * u128::try_from(tied).ok()?;
                continue;
            }
        }
        // A uniquely largest shortfall stays the winner until it reaches the next one.
        // Taking those consecutive units together gives the same order and tie behavior.
        let run = candidates.get(1).map_or(unmet.div_ceil(unit), |next| {
            unmet.saturating_sub(next.1).div_ceil(unit).max(1)
        });
        let units = run.min(left / unit);
        orders[index] = orders[index].checked_add(units)?;
        left -= units * unit;
    }
    Some(orders)
}

#[cfg(test)]
mod tests;
