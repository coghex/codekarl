//! Household validation.

use super::DataError;
use super::EconomyState;
use super::Rules;
use super::level_job_pools;
use super::missing_data;
use super::resolve_owner_shares_for;

/// Validate saved death-plan totals against the active cause profiles.
///
/// # Errors
/// Returns the place and pop containing a mismatched plan.
pub fn validate_death_plans(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    for place in &state.places {
        for (slot, pop) in place.pops.iter().enumerate() {
            if pop
                .death_plans
                .cells
                .iter()
                .flatten()
                .any(|plan| !plan.valid_for(&rules.causes))
            {
                return Err(missing_data(
                    format!("places.{}.pops.{slot}.death_plans", place.id),
                    "hourly totals do not match the cause table",
                ));
            }
        }
    }
    Ok(())
}

/// Check saved kcal pantries, meal carries and the last food measurements.
///
/// # Errors
/// Rejects inconsistent good dimensions, invalid ranges or negative quantities.
pub fn validate_food_state(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    for place in &state.places {
        for (index, pop) in place.pops.iter().enumerate() {
            let c = &pop.consumption;
            let invalid_pantry = !c.pantry_kcal.is_empty()
                && (c.pantry_kcal.len() != rules.goods.len()
                    || c.pantry_kcal
                        .iter()
                        .zip(&rules.goods)
                        .any(|(&amount, good)| amount != 0 && good.food_value() == 0));
            if invalid_pantry
                || !crate::night_soil::valid_remainder(rules, pop)
                || !c.stock_spoilage.valid_for(&pop.stock)
                || !c.pantry_spoilage.valid_for(&c.pantry_kcal)
                || !c.open_feed.valid_at_home(rules)
                || c.sick_share_millionths > 1_000_000
                || !(0..=1_000_000).contains(&c.meal_meat_alcohol_millionths)
                || c.protein_pm > 1000
                || c.food_part_pm > 1000
                || c.necessity_parts_pm.iter().any(|&part| part > 1000)
                || c.nicety_parts_pm.iter().any(|&part| part > 1000)
            {
                return Err(missing_data(
                    format!("places.{}.pops.{index}.food", place.id),
                    "invalid saved food state",
                ));
            }
        }
    }
    Ok(())
}

/// Validate saved fuel balances before a world is installed.
///
/// # Errors
/// Returns the named pop and invalid balance, total, or carry.
pub fn validate_fuel_state(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    let max_supply = rules
        .goods
        .iter()
        .map(|good| good.category_supplied("fuel", 1))
        .max()
        .unwrap_or(0);
    for place in &state.places {
        if place.dh_months.len() != 12
            || place.dh_month_days.len() != 12
            || place
                .dh_month_days
                .iter()
                .any(|days| !(28..=31).contains(days))
        {
            return Err(missing_data(
                format!("places.{}.fuel.dh_months", place.id),
                "expected twelve completed months",
            ));
        }
        if place.dh_days_now > 31 {
            return Err(missing_data(
                format!("places.{}.fuel.dh_days_now", place.id),
                "day count exceeds a month",
            ));
        }
        for (index, pop) in place.pops.iter().enumerate() {
            let entry = format!("places.{}.pops.{index}.fuel", place.id);
            let fuel = &pop.consumption;
            let holding = crate::ledger_ops::fuel_holding(rules, &pop.stock, fuel.hearth_milli)?;
            if u128::from(fuel.comfort_milli) > holding {
                return Err(missing_data(
                    format!("{entry}.comfort"),
                    "set-aside exceeds holding",
                ));
            }
            if (max_supply == 0 && fuel.hearth_milli != 0)
                || (max_supply > 0 && u128::from(fuel.hearth_milli) >= max_supply)
            {
                return Err(missing_data(
                    format!("{entry}.hearth"),
                    &format!("invalid balance {}", fuel.hearth_milli),
                ));
            }
            if fuel.fuel_burned_month > fuel.fuel_need_month {
                return Err(missing_data(
                    format!("{entry}.burned"),
                    &format!(
                        "{} exceeds need {}",
                        fuel.fuel_burned_month, fuel.fuel_need_month
                    ),
                ));
            }
            if fuel.fuel_death_carry >= 12_000_000 {
                return Err(missing_data(
                    format!("{entry}.death_carry"),
                    &format!("invalid carry {}", fuel.fuel_death_carry),
                ));
            }
        }
    }
    Ok(())
}

/// Validate saved wage offers and creditor slots before installing a loaded game.
///
/// # Errors
/// Refuses missing job offers, invalid creditor slots, zero claims and self-debt.
pub fn validate_wage_state(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    for place in &state.places {
        let mut buildings = place.buildings.clone();
        for index in 0..buildings.len() {
            let owners = resolve_owner_shares_for(&place.pops, &mut buildings, index)?;
            let building = &place.buildings[index];
            let def = rules
                .buildings
                .iter()
                .find(|item| item.id == building.kind)
                .ok_or_else(|| {
                    missing_data("wages.building".into(), "building definition missing")
                })?;
            let expected = if building.storage.is_some() {
                std::collections::BTreeSet::from(["keepers".to_owned()])
            } else if def.methods.is_empty() {
                std::collections::BTreeSet::new()
            } else {
                level_job_pools(def, &vec![1; def.methods.len()])?
                    .into_iter()
                    .map(|pool| pool.job.id)
                    .collect::<std::collections::BTreeSet<_>>()
            };
            if building.wage_offers.keys().ne(expected.iter()) {
                return Err(missing_data(
                    format!("places.{}.buildings.{index}.wage_offers", place.id),
                    "job offers do not match building type",
                ));
            }
            if def.methods.is_empty()
                && (!building.wage_arrears.is_empty() || !building.wage_current.is_empty())
            {
                return Err(missing_data(
                    format!("places.{}.buildings.{index}.wage_claims", place.id),
                    "storehouse wages do not create claims",
                ));
            }
            for (slot, amount) in building.wage_arrears.iter().chain(&building.wage_current) {
                let pop = place.pops.get(*slot as usize);
                if *amount == 0
                    || pop.is_none_or(|pop| pop.workers == 0 && pop.dependents == 0)
                    || owners.get(*slot as usize).copied().unwrap_or(0) > 0
                {
                    return Err(missing_data(
                        format!("places.{}.buildings.{index}.wage_claims", place.id),
                        "claim names an empty, missing or owner pop, or has zero value",
                    ));
                }
            }
        }
    }
    Ok(())
}
