//! Culture targets.

use super::{
    BTreeMap, DataError, EconomyState, PlaceState, PopState, Rules, culture_goods, diet_classes,
    missing_data, spoilage,
};

/// Comfort wants for a cultural profile, taking the larger whole-unit want across tiers, and a year of table salt for a pop that is
/// not short of food. A class in the list takes its share and is no good's want here (`comfort_groups`).
///
/// # Errors
/// Rejects missing profiles, inconsistent cultural data, and arithmetic overflow.
pub fn live_comfort_targets_cultured(
    rules: &Rules,
    pop: &PopState,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
    short_of_food: bool,
) -> Result<Vec<u128>, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let fail = || {
        missing_data(
            "market.comfort".into(),
            "invalid cultural target or arithmetic overflow",
        )
    };
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(fail)?;
    let profiles = rules.comfort_profiles.get(&pop.kind).ok_or_else(fail)?;
    let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let mut result = vec![0_u128; rules.goods.len()];
    for (name, expectation, tier) in [
        ("niceties", kind.niceties_expectation_pm, 1_u8),
        ("luxuries", kind.luxuries_expectation_pm, 2_u8),
    ] {
        let rows = crate::comfort_groups::comfort_rows(
            rules,
            profiles.get(name).ok_or_else(fail)?,
            culture,
            present,
        )
        .ok_or_else(fail)?;
        let total = ExactRatio::new(
            BigInt::from(people)
                * BigInt::from(100)
                * BigInt::from(expectation)
                * BigInt::from(240),
            BigInt::from(1000),
        );
        let targets = culture_goods::exact_group_targets(
            &total,
            &rows,
            rules.goods_foundation.trial_pm,
            wealth,
            100,
        )
        .ok_or_else(fail)?;
        for (index, (good, target)) in rules.goods.iter().zip(targets).enumerate() {
            let value = if tier == 1 {
                good.niceties_centi
            } else {
                good.luxuries_centi
            };
            if target == ExactRatio::ZERO {
                continue;
            }
            if value == 0 {
                return Err(fail());
            }
            let days = spoilage::keep_days(good.spoil_ppm).ok_or_else(fail)?;
            let bounded = if let Some(days) = days
                && days < 240
            {
                target * BigInt::from(days) / BigInt::from(240)
            } else {
                target
            };
            let units = u128::try_from((bounded / BigInt::from(value)).ceil().to_integer())
                .map_err(|_| fail())?;
            result[index] = result[index].max(units);
        }
    }
    if !short_of_food {
        for (target, good) in result.iter_mut().zip(&rules.goods) {
            *target = (*target).max(crate::food_energy::table_salt_for_a_year(good, people));
        }
    }
    Ok(result)
}

/// The goods under trial in a diet profile with class entries (dairy, fish), by the accepted class calculation: the unknown present goods
/// whose nominal trial target, before anything held or funded, is above 0 (CK-463 section 1.2).
fn class_trial_goods(
    rules: &Rules,
    place: &PlaceState,
    profile: &BTreeMap<String, u16>,
    total: u128,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
    wealth: u16,
) -> Result<Vec<usize>, DataError> {
    let fail = || {
        missing_data(
            "culture_goods.contact".into(),
            "invalid class target or arithmetic overflow",
        )
    };
    let knowledge = culture
        .iter()
        .zip(present)
        .map(|(good, &present)| diet_classes::Knowledge {
            known: good.known,
            present,
            factor_pm: good.factor_pm,
        })
        .collect::<Vec<_>>();
    let base_prices;
    let prices = if place.prices_milli.len() == rules.goods.len() {
        &place.prices_milli
    } else {
        base_prices = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect::<Vec<_>>();
        &base_prices
    };
    let prepared = diet_classes::prepare_diet(
        rules,
        profile,
        &knowledge,
        prices,
        total,
        rules.goods_foundation.trial_pm,
        wealth,
    )
    .ok_or_else(fail)?;
    Ok(prepared
        .targets
        .trials
        .iter()
        .filter(|trial| trial.shortfall > 0)
        .map(|trial| trial.good)
        .collect())
}

/// The goods a pop's culture has a positive trial target for at the day's snapshot, whether or not the row is funded (CK-463 section
/// 1.2): the unknown goods present at the place that a diet or comfort profile of the pop lists, whose floored trial target (CK-462
/// section 3.3) is above 0.
pub(super) fn trial_target_goods(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
) -> Result<Vec<usize>, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let fail = || {
        missing_data(
            "culture_goods.contact".into(),
            "invalid cultural target or arithmetic overflow",
        )
    };
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let mut found = vec![false; rules.goods.len()];
    let note = |found: &mut [bool], rows: &[culture_goods::ProfileRow], positive: &[bool]| {
        for (index, (row, positive)) in rows.iter().zip(positive).enumerate() {
            if !row.known && row.present && row.share_pm > 0 && *positive {
                found[index] = true;
            }
        }
    };
    if let Some(profile) = rules.diet_profiles.get(&pop.kind) {
        let (total, _) = super::food_targets::food_total(rules, place, pop_index)?;
        if let Some(rows) = culture_goods::profile_rows(rules, profile, culture, present) {
            let targets =
                culture_goods::targets(total, &rows, rules.goods_foundation.trial_pm, wealth)
                    .ok_or_else(fail)?;
            let positive = targets.iter().map(|target| *target > 0).collect::<Vec<_>>();
            note(&mut found, &rows, &positive);
        } else if culture.len() == rules.goods.len() && present.len() == rules.goods.len() {
            for good in class_trial_goods(rules, place, profile, total, culture, present, wealth)? {
                found[good] = true;
            }
        }
    }
    if let (Some(kind), Some(profiles)) = (
        rules.pop_types.iter().find(|kind| kind.id == pop.kind),
        rules.comfort_profiles.get(&pop.kind),
    ) {
        let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
        for (name, expectation) in [
            ("niceties", kind.niceties_expectation_pm),
            ("luxuries", kind.luxuries_expectation_pm),
        ] {
            let Some(profile) = profiles.get(name) else {
                continue;
            };
            let Some(rows) = crate::comfort_groups::comfort_rows(rules, profile, culture, present)
            else {
                continue;
            };
            let total = ExactRatio::new(
                BigInt::from(people)
                    * BigInt::from(100)
                    * BigInt::from(expectation)
                    * BigInt::from(240),
                BigInt::from(1000),
            );
            let targets = culture_goods::exact_group_targets(
                &total,
                &rows,
                rules.goods_foundation.trial_pm,
                wealth,
                100,
            )
            .ok_or_else(fail)?;
            let positive = targets
                .iter()
                .map(|target| *target > ExactRatio::ZERO)
                .collect::<Vec<_>>();
            note(&mut found, &rows, &positive);
        }
    }
    Ok(found
        .into_iter()
        .enumerate()
        .filter_map(|(index, hit)| hit.then_some(index))
        .collect())
}

/// First contact through trial demand (CK-463 section 1.2a), once for the day's snapshot: a culture whose pop has a positive trial
/// target for a good it has never met meets it today. Only goods with no arrival and not known are looked at, so after the first
/// contact a good costs nothing here.
///
/// # Errors
/// Returns an error for inconsistent culture goods.
pub fn record_trial_contacts(
    rules: &Rules,
    state: &mut EconomyState,
    year: u16,
) -> Result<(), DataError> {
    if state.culture_goods.is_empty() {
        return Ok(());
    }
    let mut contacts = Vec::new();
    for place in &state.places {
        let presence = place
            .market
            .day_presence(rules.goods.len())
            .ok_or_else(|| missing_data("market.presence".into(), "invalid saved snapshot"))?;
        for (pop_index, pop) in place.pops.iter().enumerate() {
            let Some(entries) = state.culture_goods.get(&pop.culture) else {
                continue;
            };
            let unmet = |entry: &culture_goods::CultureGood, here: bool| {
                here && !entry.known && entry.arrival.is_none()
            };
            if !entries
                .iter()
                .zip(&presence)
                .any(|(entry, here)| unmet(entry, *here))
            {
                continue;
            }
            for index in trial_target_goods(rules, place, pop_index, entries, &presence)? {
                if unmet(&entries[index], true) {
                    contacts.push((pop.culture.clone(), index));
                }
            }
        }
    }
    for (culture, index) in contacts {
        if let Some(entry) = state
            .culture_goods
            .get_mut(&culture)
            .and_then(|entries| entries.get_mut(index))
        {
            entry.contact(year);
        }
    }
    Ok(())
}

/// The places where a pop of each culture currently has a positive trial target for each good it does not know, as of the day's
/// snapshot (CK-463 section 3.4, the progress tooltip's places): `(culture, good index)` to the place ids in scenario order.
///
/// # Errors
/// Returns an error when a saved market snapshot or a profile cannot be read.
pub fn culture_trial_places(
    rules: &Rules,
    state: &EconomyState,
) -> Result<BTreeMap<(String, usize), Vec<String>>, DataError> {
    let mut result = BTreeMap::<(String, usize), Vec<String>>::new();
    for place in &state.places {
        let presence = place
            .market
            .day_presence(rules.goods.len())
            .ok_or_else(|| missing_data("market.presence".into(), "invalid saved snapshot"))?;
        for (pop_index, pop) in place.pops.iter().enumerate() {
            let Some(entries) = state.culture_goods.get(&pop.culture) else {
                continue;
            };
            if !entries
                .iter()
                .zip(&presence)
                .any(|(entry, here)| *here && !entry.known)
            {
                continue;
            }
            for index in trial_target_goods(rules, place, pop_index, entries, &presence)? {
                let places = result.entry((pop.culture.clone(), index)).or_default();
                if places.last() != Some(&place.id) {
                    places.push(place.id.clone());
                }
            }
        }
    }
    Ok(result)
}

/// Check that a loaded world has one valid goods table for every culture.
///
/// # Errors
/// Returns an error for a missing, unexpected, malformed, or out-of-range table.
pub fn validate_culture_goods(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    if state.places.is_empty() && state.culture_goods.is_empty() {
        return Ok(());
    }
    if state.culture_goods.len() != rules.peoples.cultures.len() {
        return Err(missing_data(
            "culture_goods".into(),
            "culture count mismatch",
        ));
    }
    for culture in &rules.peoples.cultures {
        let entries = state.culture_goods.get(&culture.id).ok_or_else(|| {
            missing_data(format!("culture_goods.{}", culture.id), "culture missing")
        })?;
        if entries.len() != rules.goods.len()
            || entries.iter().any(|entry| {
                !(rules.goods_foundation.floor_pm..=rules.goods_foundation.ceiling_pm)
                    .contains(&entry.factor_pm)
            })
        {
            return Err(missing_data(
                format!("culture_goods.{}", culture.id),
                "invalid goods table",
            ));
        }
    }
    Ok(())
}

/// Adds the day's use to each culture's saved annual amounts; the first use of a good is its first contact (CK-463 section 1.2).
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn credit_culture_use(
    state: &mut EconomyState,
    used: &BTreeMap<(String, usize), u128>,
    year: u16,
) -> Result<(), DataError> {
    for ((culture, good), amount) in used {
        if let Some(entries) = state.culture_goods.get_mut(culture) {
            let entry = entries.get_mut(*good).ok_or_else(|| {
                missing_data(format!("culture_goods.{culture}"), "good count mismatch")
            })?;
            entry
                .add_used(*amount, year)
                .ok_or_else(|| missing_data("culture_goods.used_year".into(), "use overflow"))?;
        }
    }
    Ok(())
}

/// The heads (workers and dependents) of every culture with a pop, over all places.
///
/// # Errors
/// Returns an error if the heads overflow.
pub fn culture_populations(state: &EconomyState) -> Result<BTreeMap<String, u64>, DataError> {
    let mut populations = BTreeMap::<String, u64>::new();
    for pop in state.places.iter().flat_map(|place| &place.pops) {
        let heads = pop.workers.checked_add(pop.dependents).ok_or_else(|| {
            missing_data("culture_goods.population".into(), "population overflow")
        })?;
        let count = populations.entry(pop.culture.clone()).or_default();
        *count = count.checked_add(heads).ok_or_else(|| {
            missing_data("culture_goods.population".into(), "population overflow")
        })?;
    }
    Ok(populations)
}
