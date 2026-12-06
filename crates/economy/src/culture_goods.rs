//! Cultural taste demand calculations. All quantities here are integer and deterministic.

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
        &num_rational::BigRational::from_integer(total.into()),
        rows,
        unit_values,
        trial_pm,
        wealth_pm,
    )
}

/// Exact variant for fractional daily group totals such as cohort food burn.
#[must_use]
pub fn daily_known_wanted_exact(
    total: &num_rational::BigRational,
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
    total: &num_rational::BigRational,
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
            if !row.known || value == num_rational::BigRational::from_integer(0.into()) {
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
    total: &num_rational::BigRational,
    rows: &[ProfileRow],
    trial_pm: u16,
    wealth_pm: u16,
    quantum: u64,
) -> Option<Vec<num_rational::BigRational>> {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    let zero = BigRational::from_integer(0.into());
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
            result[index] = BigRational::from_integer(trial);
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
    use num_bigint::BigInt;
    use num_rational::BigRational;
    use std::collections::BTreeMap;
    let mut additions = BTreeMap::<(String, usize), u128>::new();
    for (place_index, place) in state.places.iter().enumerate() {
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
            let (cells, _) = crate::food_energy::household_burn(rules, place, pop_index)?;
            let burn = cells
                .into_iter()
                .fold(BigRational::from_integer(0.into()), |sum, cell| {
                    sum + cell.food_burn
                });
            let food_units: Vec<u64> = rules.goods.iter().map(|good| good.kcal).collect();
            let targets = crate::diet_classes::group_targets(
                &burn,
                &weights,
                &knowledge,
                rules.goods_foundation.trial_pm,
                wealth,
            )?;
            let food = crate::diet_classes::known_wanted_milli(
                &weights,
                &knowledge,
                &food_units,
                &targets,
            )?;
            let kind = rules.pop_types.iter().find(|kind| kind.id == pop.kind)?;
            let people = u128::from(pop.workers.checked_add(pop.dependents)?);
            let profiles = rules.comfort_profiles.get(&pop.kind)?;
            let mut groups = vec![food];
            for (name, expectation, unit) in [
                ("niceties", kind.niceties_expectation_pm, 1_u8),
                ("luxuries", kind.luxuries_expectation_pm, 2_u8),
            ] {
                let rows = profile_rows(rules, profiles.get(name)?, culture, &present)?;
                let amount = BigRational::new(
                    BigInt::from(people) * BigInt::from(100) * BigInt::from(expectation),
                    BigInt::from(1000),
                );
                let unit_values: Vec<u64> = rules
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
                groups.push(daily_known_wanted_quantized(
                    &amount,
                    &rows,
                    &unit_values,
                    rules.goods_foundation.trial_pm,
                    wealth,
                    100,
                )?);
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
    }
    let mut next = state.culture_goods.clone();
    for ((culture, index), amount) in additions {
        next.get_mut(&culture)?.get_mut(index)?.add_wanted(amount)?;
    }
    state.culture_goods = next;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(share_pm: u16, factor_pm: u16, known: bool, present: bool) -> ProfileRow {
        ProfileRow {
            share_pm,
            factor_pm,
            known,
            present,
        }
    }
    #[test]
    fn profile_rows_follow_good_order_and_cultural_state() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let fish = crate::fixtures::good(&rules, "white_fish");
        let mut culture = vec![
            CultureGood {
                known: false,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0
            };
            rules.goods.len()
        ];
        culture[fish].known = true;
        culture[fish].factor_pm = 1500;
        let mut present = vec![false; rules.goods.len()];
        present[oats] = true;
        let profile = std::collections::BTreeMap::from([
            ("white_fish".to_owned(), 300),
            ("oats".to_owned(), 700),
        ]);
        let rows = profile_rows(&rules, &profile, &culture, &present).unwrap();
        assert_eq!(rows[oats], row(700, 1000, false, true));
        assert_eq!(rows[fish], row(300, 1500, true, false));
        assert_eq!(
            rows.iter()
                .map(|entry| u64::from(entry.share_pm))
                .sum::<u64>(),
            1000
        );
    }
    #[test]
    fn reweighted_shares_preserve_one_million_and_tie_in_good_order() {
        // Apples precede ale, mead and honey in authored good order.
        let rows = [
            row(100, 1000, true, true),
            row(600, 1000, true, true),
            row(200, 2000, true, true),
            row(100, 1000, true, true),
        ];
        assert_eq!(
            known_shares(&rows).unwrap(),
            [83_334, 500_000, 333_333, 83_333]
        );
        assert_eq!(
            known_shares(&[row(1, 250, true, true), row(999, 2000, true, true)]).unwrap(),
            [125, 999_875]
        );
    }
    #[test]
    fn trials_are_carved_out_and_unknown_remainder_is_unassigned() {
        let rows = [row(600, 1000, true, true), row(400, 1000, false, true)];
        assert_eq!(targets(1000, &rows, 100, 1000).unwrap(), [960, 40]);
        assert_eq!(targets(1000, &rows, 100, 500).unwrap(), [980, 20]);
        let mut many = vec![row(1, 250, true, true)];
        many.extend((0..11).map(|i| row(if i < 2 { 90 } else { 91 }, 1000, false, true)));
        let actual = targets(1000, &many, 100, 1000).unwrap();
        assert_eq!(actual[0], 901);
        assert!(actual[1..].iter().all(|v| *v == 9));
        many[0].known = false;
        many[0].present = false;
        let actual = targets(1000, &many, 100, 1000).unwrap();
        assert_eq!(actual.iter().sum::<u128>(), 99);
    }

    #[test]
    fn daily_wanted_and_realised_food_use_round_at_the_unit_boundary() {
        assert_eq!(wanted_thousandths(600, 500_000, 150), Some(2000));
        assert_eq!(food_used_thousandths(100, 300), Some(333));
    }
    #[test]
    fn nominal_wanted_uses_the_post_trial_remainder_and_rounds_only_at_good_units() {
        let rows = [row(600, 1000, true, true), row(400, 1000, false, true)];
        assert_eq!(
            daily_known_wanted(1000, &rows, &[100, 100], 100, 1000),
            Some(vec![9600, 0])
        );
        let known = [row(500, 1000, true, true), row(500, 1000, true, true)];
        assert_eq!(
            daily_known_wanted(1, &known, &[3, 3], 100, 1000),
            Some(vec![166, 166])
        );
        assert_eq!(daily_known_wanted(1, &known, &[0, 3], 100, 1000), None);
        let half = num_rational::BigRational::new(1.into(), 2.into());
        assert_eq!(
            daily_known_wanted_exact(&half, &known, &[3, 3], 100, 1000),
            Some(vec![83, 83])
        );
        let comfort = num_rational::BigRational::from_integer(1000.into());
        assert_eq!(
            daily_known_wanted_quantized(&comfort, &rows, &[100, 100], 100, 1000, 100),
            Some(vec![10000, 0])
        );
        let fractional = num_rational::BigRational::new(2001.into(), 2.into());
        assert_eq!(
            exact_group_targets(&fractional, &rows, 100, 1000, 1),
            Some(vec![
                num_rational::BigRational::new(1921.into(), 2.into()),
                num_rational::BigRational::from_integer(40.into()),
            ])
        );
    }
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
}

impl CultureGood {
    /// Mark a good known through a future event or technology.
    pub fn introduce(&mut self) {
        self.known = true;
    }

    /// Credit an event's use in thousandths of a good unit.
    ///
    /// # Errors
    /// Returns `None` if the saved annual total would overflow.
    #[must_use]
    pub fn add_used(&mut self, units_milli: u128) -> Option<()> {
        self.used_year = self.used_year.checked_add(units_milli)?;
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
        self.wanted_year.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            known: bool::decode(input)?,
            factor_pm: u16::decode(input)?,
            used_year: u128::decode(input)?,
            wanted_year: u128::decode(input)?,
        })
    }
}

/// Apply the superculture defaults, then the culture's additions and factor overrides.
#[must_use]
pub fn opening(goods: &[String], parent: &Defaults, local: &Defaults) -> Vec<CultureGood> {
    goods
        .iter()
        .map(|id| CultureGood {
            known: parent.known.contains(id) || local.known.contains(id),
            factor_pm: local
                .factor
                .get(id)
                .or_else(|| parent.factor.get(id))
                .copied()
                .unwrap_or(1000),
            used_year: 0,
            wanted_year: 0,
        })
        .collect()
}

/// Monthly learning and, on 1 January, the annual taste update followed by reset.
/// The given prices and learning rates are in the same good order as `entries`.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The monthly update needs the culture, good data and habit limits together."
)]
pub fn advance(
    entries: &mut [CultureGood],
    people: u64,
    learn_pm: &[u16],
    prices: &[u64],
    january: bool,
    drift_pm: u16,
    floor: u16,
    ceiling: u16,
) -> Option<()> {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    if entries.len() != prices.len()
        || entries.len() != learn_pm.len()
        || learn_pm.contains(&0)
        || drift_pm > 1000
        || floor > ceiling
    {
        return None;
    }
    let known_before: Vec<bool> = entries.iter().map(|entry| entry.known).collect();
    for (entry, rate) in entries.iter_mut().zip(learn_pm) {
        let target = (u128::from(people) * u128::from(*rate)).div_ceil(1000);
        if !entry.known
            && people > 0
            && entry.used_year > 0
            && entry.used_year >= target.checked_mul(1000)?
        {
            entry.known = true;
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
    if used != BigInt::from(0) && wanted != BigInt::from(0) {
        for ((entry, price), known) in entries.iter_mut().zip(prices).zip(&known_before) {
            if !*known || entry.wanted_year == 0 {
                continue;
            }
            let ratio = BigRational::new(
                BigInt::from(entry.used_year) * BigInt::from(*price) * &wanted,
                &used * BigInt::from(entry.wanted_year) * BigInt::from(*price),
            );
            let factor = BigRational::from_integer(entry.factor_pm.into());
            let next = &factor
                + (&factor * ratio - &factor) * BigRational::new(drift_pm.into(), 1000.into());
            let bounded = next
                .round()
                .to_integer()
                .clamp(BigInt::from(floor), BigInt::from(ceiling));
            entry.factor_pm = u16::try_from(bounded).ok()?;
        }
    }
    for entry in entries {
        entry.used_year = 0;
        entry.wanted_year = 0;
    }
    Some(())
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use ck_sim::Canonical;
    #[test]
    fn defaults_add_knowledge_and_replace_factors() {
        let parent = Defaults {
            known: vec!["a".into()],
            factor: [("a".into(), 1250)].into(),
        };
        let local = Defaults {
            known: vec!["b".into()],
            factor: [("a".into(), 1500)].into(),
        };
        let state = opening(&["a".into(), "b".into(), "c".into()], &parent, &local);
        assert_eq!(
            state
                .iter()
                .map(|e| (e.known, e.factor_pm))
                .collect::<Vec<_>>(),
            [(true, 1500), (true, 1000), (false, 1000)]
        );
    }
    #[test]
    fn learning_precedes_january_update_and_saved_counts_round_trip() {
        let mut state = opening(&["a".into()], &Defaults::default(), &Defaults::default());
        state[0].used_year = 99_000;
        advance(&mut state, 2000, &[50], &[10], false, 100, 250, 2000).unwrap();
        assert!(!state[0].known);
        state[0].used_year = 100_000;
        state[0].wanted_year = 50_000;
        state[0] = CultureGood::from_bytes(&state[0].to_bytes().unwrap()).unwrap();
        advance(&mut state, 2000, &[50], &[10], true, 100, 250, 2000).unwrap();
        assert!(state[0].known);
        assert_eq!(
            (state[0].factor_pm, state[0].used_year, state[0].wanted_year),
            (1000, 0, 0)
        );
        advance(&mut state, 0, &[50], &[10], false, 100, 250, 2000).unwrap();
        assert!(state[0].known);
    }
    #[test]
    fn habit_handles_equal_zero_and_double_use_with_one_rounding() {
        let mut state = opening(
            &["a".into(), "b".into()],
            &Defaults {
                known: vec!["a".into(), "b".into()],
                ..Defaults::default()
            },
            &Defaults::default(),
        );
        state[0].used_year = 2000;
        state[0].wanted_year = 1000;
        state[1].used_year = 0;
        state[1].wanted_year = 1000;
        advance(&mut state, 20, &[50, 50], &[10, 10], true, 100, 250, 2000).unwrap();
        assert_eq!((state[0].factor_pm, state[1].factor_pm), (1100, 900));
    }
    #[test]
    fn habit_rounds_the_exact_half_up_before_clamping() {
        let mut state = opening(
            &["a".into(), "b".into()],
            &Defaults {
                known: vec!["a".into(), "b".into()],
                ..Defaults::default()
            },
            &Defaults::default(),
        );
        state[0].factor_pm = 500;
        state[0].used_year = 5;
        state[1].used_year = 3;
        state[0].wanted_year = 1;
        state[1].wanted_year = 1;
        advance(&mut state, 20, &[50, 50], &[10, 10], true, 100, 250, 2000).unwrap();
        assert_eq!(state[0].factor_pm, 513);
    }

    #[test]
    fn empty_cultures_and_zero_use_never_learn_and_population_changes_threshold() {
        let mut state = opening(&["a".into()], &Defaults::default(), &Defaults::default());
        state[0].used_year = 75_000;
        advance(&mut state, 0, &[50], &[10], false, 100, 250, 2000).unwrap();
        assert!(!state[0].known);
        advance(&mut state, 2000, &[50], &[10], false, 100, 250, 2000).unwrap();
        assert!(!state[0].known);
        advance(&mut state, 1500, &[50], &[10], false, 100, 250, 2000).unwrap();
        assert!(state[0].known);
        let mut none = opening(&["a".into()], &Defaults::default(), &Defaults::default());
        advance(&mut none, 1, &[50], &[10], false, 100, 250, 2000).unwrap();
        assert!(!none[0].known);
    }

    #[test]
    fn habit_preserves_equal_or_unwanted_shares_and_clamps_both_limits() {
        let defaults = Defaults {
            known: vec!["a".into(), "b".into(), "c".into()],
            ..Defaults::default()
        };
        let mut state = opening(
            &["a".into(), "b".into(), "c".into()],
            &defaults,
            &Defaults::default(),
        );
        state[0].used_year = 1000;
        state[0].wanted_year = 1000;
        state[1].used_year = 1000;
        state[1].wanted_year = 1000;
        state[2].used_year = 9_000; // No want: excluded entirely.
        advance(
            &mut state,
            20,
            &[50, 50, 50],
            &[10, 10, 10],
            true,
            100,
            250,
            2000,
        )
        .unwrap();
        assert_eq!(
            state
                .iter()
                .map(|entry| entry.factor_pm)
                .collect::<Vec<_>>(),
            [1000, 1000, 1000]
        );
        state[0].factor_pm = 1990;
        state[1].factor_pm = 260;
        state[0].used_year = 2000;
        state[0].wanted_year = 1000;
        state[1].used_year = 0;
        state[1].wanted_year = 1000;
        advance(
            &mut state,
            20,
            &[50, 50, 50],
            &[10, 10, 10],
            true,
            100,
            250,
            2000,
        )
        .unwrap();
        assert_eq!((state[0].factor_pm, state[1].factor_pm), (2000, 250));
    }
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

/// Food order inputs retaining CK-458's exact kcal until the stated whole-unit conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactFoodRow {
    /// Nominal kcal target after trial carve-outs.
    pub target_kcal: num_rational::BigRational,
    /// This good's held kcal.
    pub held_kcal: num_rational::BigRational,
    /// Kcal per whole unit.
    pub unit_kcal: u64,
    /// Known good's share in parts per million; zero for trials.
    pub share_ppm: u32,
    /// Whether this good is under trial.
    pub trial: bool,
}

/// Convert a trial-food group while preserving exact targets and holdings.
/// The exact room is floored once to whole kcal before whole units are assigned.
#[must_use]
pub fn joint_food_orders_exact(
    room: &num_rational::BigRational,
    rows: &[ExactFoodRow],
) -> Option<Vec<u128>> {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    let zero = BigRational::from_integer(0.into());
    if rows.iter().any(|row| {
        row.unit_kcal == 0
            || row.share_ppm > 1_000_000
            || row.target_kcal < zero
            || row.held_kcal < zero
    }) {
        return None;
    }
    let mut left = u128::try_from(room.clone().max(zero.clone()).floor().to_integer()).ok()?;
    let mut orders = vec![0_u128; rows.len()];
    for (index, row) in rows.iter().enumerate().filter(|(_, row)| row.trial) {
        let shortfall = (&row.target_kcal - &row.held_kcal).max(zero.clone());
        let wanted = u128::try_from(
            (shortfall / BigInt::from(row.unit_kcal))
                .ceil()
                .to_integer(),
        )
        .ok()?;
        let unit = u128::from(row.unit_kcal);
        let units = wanted.min(left / unit);
        orders[index] = units;
        left -= units * unit;
    }
    let known_room = left;
    for (index, row) in rows.iter().enumerate().filter(|(_, row)| !row.trial) {
        let shortfall = (&row.target_kcal - &row.held_kcal).max(zero.clone());
        let allocation = BigRational::new(
            BigInt::from(known_room) * BigInt::from(row.share_ppm),
            BigInt::from(1_000_000),
        );
        let units = u128::try_from(
            (shortfall.min(allocation) / BigInt::from(row.unit_kcal))
                .floor()
                .to_integer(),
        )
        .ok()?;
        orders[index] = units;
        left = left.checked_sub(units.checked_mul(u128::from(row.unit_kcal))?)?;
    }
    loop {
        let mut candidates = Vec::new();
        for (index, row) in rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.trial && u128::from(row.unit_kcal) <= left)
        {
            let filled = BigInt::from(orders[index]) * BigInt::from(row.unit_kcal);
            let unmet = (&row.target_kcal - &row.held_kcal - filled).max(zero.clone());
            if unmet > zero {
                candidates.push((index, unmet));
            }
        }
        candidates.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let Some((index, unmet)) = candidates.first() else {
            break;
        };
        let unit = u128::from(rows[*index].unit_kcal);
        let tied = candidates
            .iter()
            .take_while(|candidate| candidate.1 == *unmet)
            .count();
        if tied > 1
            && candidates[..tied]
                .iter()
                .all(|(i, _)| u128::from(rows[*i].unit_kcal) == unit)
        {
            let lower = candidates
                .get(tied)
                .map_or_else(|| zero.clone(), |candidate| candidate.1.clone());
            let rounds =
                u128::try_from(((unmet - lower) / BigInt::from(unit)).floor().to_integer())
                    .ok()?
                    .min(left / unit / u128::try_from(tied).ok()?);
            if rounds > 0 {
                for (i, _) in &candidates[..tied] {
                    orders[*i] = orders[*i].checked_add(rounds)?;
                }
                left -= rounds * unit * u128::try_from(tied).ok()?;
                continue;
            }
        }
        let run = if let Some((_, second)) = candidates.get(1) {
            let difference = (unmet - second).max(zero.clone());
            u128::try_from((difference / BigInt::from(unit)).ceil().to_integer())
                .ok()?
                .max(1)
        } else {
            u128::try_from((unmet / BigInt::from(unit)).ceil().to_integer()).ok()?
        };
        let units = run.min(left / unit);
        orders[*index] = orders[*index].checked_add(units)?;
        left -= units * unit;
    }
    Some(orders)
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
mod food_order_tests {
    use super::*;
    #[test]
    fn exact_trial_orders_floor_room_once_and_keep_fractional_shortfall() {
        use num_rational::BigRational;
        let ratio = |n: i64, d: i64| BigRational::new(n.into(), d.into());
        let trial = ExactFoodRow {
            target_kcal: ratio(3, 2),
            held_kcal: ratio(2, 5),
            unit_kcal: 1,
            share_ppm: 0,
            trial: true,
        };
        assert_eq!(
            joint_food_orders_exact(&ratio(29, 10), std::slice::from_ref(&trial)),
            Some(vec![2])
        );
        assert_eq!(
            joint_food_orders_exact(&ratio(19, 10), std::slice::from_ref(&trial)),
            Some(vec![1])
        );
        assert_eq!(
            joint_food_orders_exact(&ratio(9, 10), &[trial]),
            Some(vec![0])
        );
        let a = ExactFoodRow {
            target_kcal: ratio(960, 1),
            held_kcal: ratio(0, 1),
            unit_kcal: 100,
            share_ppm: 1_000_000,
            trial: false,
        };
        let b = ExactFoodRow {
            target_kcal: ratio(40, 1),
            held_kcal: ratio(0, 1),
            unit_kcal: 100,
            share_ppm: 0,
            trial: true,
        };
        assert_eq!(
            joint_food_orders_exact(&ratio(1000, 1), &[a, b]),
            Some(vec![9, 1])
        );
        let large = ExactFoodRow {
            target_kcal: ratio(1_000_000_000, 1),
            held_kcal: ratio(0, 1),
            unit_kcal: 1,
            share_ppm: 0,
            trial: false,
        };
        assert_eq!(
            joint_food_orders_exact(&ratio(1_000_000_001, 1), &[large.clone(), large]),
            Some(vec![500_000_001, 500_000_000])
        );
    }
    #[test]
    fn remaining_room_breaks_ties_in_good_order_and_batches_one_unmet_good() {
        let row = FoodRow {
            target_kcal: 500,
            held_kcal: 0,
            unit_kcal: 100,
            share_ppm: 0,
            trial: false,
        };
        assert_eq!(joint_food_orders(300, &[row, row]), Some(vec![2, 1]));
        let large = FoodRow {
            target_kcal: 1_000_000_000,
            unit_kcal: 1,
            ..row
        };
        assert_eq!(
            joint_food_orders(1_000_000_000, &[large]),
            Some(vec![1_000_000_000])
        );
        assert_eq!(
            joint_food_orders(1_000_000_001, &[large, large]),
            Some(vec![500_000_001, 500_000_000])
        );
    }
    #[test]
    fn batched_remaining_food_matches_one_unit_at_a_time() {
        for a in 1..=4_u64 {
            for b in 1..=4_u64 {
                for x in 0..=8_u128 {
                    for y in 0..=8_u128 {
                        for room in 0..=16_u128 {
                            let row = |target_kcal, unit_kcal| FoodRow {
                                target_kcal,
                                held_kcal: 0,
                                unit_kcal,
                                share_ppm: 0,
                                trial: false,
                            };
                            let rows = [row(x, a), row(y, b)];
                            let mut expected = vec![0_u128; 2];
                            let mut left = room;
                            loop {
                                let next = (0..2)
                                    .filter(|&i| u128::from(rows[i].unit_kcal) <= left)
                                    .filter_map(|i| {
                                        let unmet = rows[i].target_kcal.saturating_sub(
                                            expected[i] * u128::from(rows[i].unit_kcal),
                                        );
                                        (unmet > 0).then_some((i, unmet))
                                    })
                                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
                                let Some((i, _)) = next else {
                                    break;
                                };
                                expected[i] += 1;
                                left -= u128::from(rows[i].unit_kcal);
                            }
                            assert_eq!(joint_food_orders(room, &rows), Some(expected));
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn trial_unit_fits_inside_room_before_known_food() {
        let a = FoodRow {
            target_kcal: 960,
            held_kcal: 0,
            unit_kcal: 100,
            share_ppm: 1_000_000,
            trial: false,
        };
        let b = FoodRow {
            target_kcal: 40,
            held_kcal: 0,
            unit_kcal: 100,
            share_ppm: 0,
            trial: true,
        };
        assert_eq!(joint_food_orders(1000, &[a, b]), Some(vec![9, 1]));
        let held = FoodRow {
            held_kcal: 300,
            ..a
        };
        assert_eq!(joint_food_orders(700, &[held, b]), Some(vec![6, 1]));
        assert_eq!(joint_food_orders(50, &[a, b]), Some(vec![0, 0]));
    }
    #[test]
    fn all_known_food_retains_the_existing_per_good_ceiling() {
        let a = FoodRow {
            target_kcal: 600,
            held_kcal: 0,
            unit_kcal: 500,
            share_ppm: 600_000,
            trial: false,
        };
        let b = FoodRow {
            target_kcal: 400,
            held_kcal: 0,
            unit_kcal: 200,
            share_ppm: 400_000,
            trial: false,
        };
        assert_eq!(food_orders(1000, &[a, b]), Some(vec![2, 2]));
    }
}
