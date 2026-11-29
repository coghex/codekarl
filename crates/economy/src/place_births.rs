//! Noon delivery planning for anonymous at-home women.

use num_bigint::BigInt;
use num_rational::BigRational;

use crate::{DataError, PlaceState, Rules, births, missing_data, population::Population};

fn fail() -> DataError {
    missing_data(
        "births.plan".into(),
        "inconsistent census, food, rules, or arithmetic",
    )
}

fn food_days(rules: &Rules, place: &PlaceState, pop_index: usize) -> Result<u64, DataError> {
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(fail)?
        .saturating_sub(place.trade.away(pop_index));
    if people == 0 {
        return Ok(0);
    }
    let held = crate::held_hunger(rules, pop)?;
    let accounts = place
        .buildings
        .iter()
        .filter_map(|building| building.storehouse_accounts.as_ref())
        .filter_map(|accounts| accounts.pops.get(pop_index))
        .try_fold(0_u128, |sum, account| {
            sum.checked_add(crate::account_hunger(rules, account)?)
                .ok_or_else(fail)
        })?;
    let days = held.checked_add(accounts).ok_or_else(fail)? / (u128::from(people) * 100);
    Ok(u64::try_from(days).unwrap_or(u64::MAX))
}

/// Plan the next noon-to-noon deliveries from the current place snapshot.
/// `named` is in pop order and `law_enforced` says whether religious marriage limits apply.
///
/// # Errors
/// Returns a data error without changing the place if any census or input is inconsistent.
pub fn plan(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    shelter: u64,
    law_enforced: bool,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let home = place
        .pops
        .iter()
        .zip(named)
        .enumerate()
        .map(|(index, (pop, named))| {
            place
                .trade
                .anonymous_at_home(index, &pop.cells, named)
                .ok_or_else(fail)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut totals = Vec::with_capacity(home.len());
    let (mut place_men, mut place_women) = (0_u64, 0_u64);
    for (home, named) in home.iter().zip(named) {
        let men = home
            .men
            .adults
            .checked_add(home.men.disabled)
            .and_then(|v| v.checked_add(named.men.adults))
            .and_then(|v| v.checked_add(named.men.disabled))
            .ok_or_else(fail)?;
        let women = home
            .women
            .adults
            .checked_add(home.women.disabled)
            .and_then(|v| v.checked_add(named.women.adults))
            .and_then(|v| v.checked_add(named.women.disabled))
            .ok_or_else(fail)?;
        place_men = place_men.checked_add(men).ok_or_else(fail)?;
        place_women = place_women.checked_add(women).ok_or_else(fail)?;
        totals.push((men, women));
    }
    let fill = crate::housing_fill(rules, place, shelter)?;
    let mut plans = Vec::with_capacity(place.pops.len());
    for (index, pop) in place.pops.iter().enumerate() {
        let curve = |id: &str, x: u64| -> Result<BigRational, DataError> {
            let points = rules.curves.get(id).ok_or_else(fail)?;
            Ok(BigRational::from_integer(BigInt::from(crate::curve_value(
                points, x,
            )?)))
        };
        let satisfaction = rules.curves.get("births_satisfaction").ok_or_else(fail)?;
        let inputs = births::DailyInputs {
            adult_women: home[index].women.adults,
            disabled_women: home[index].women.disabled,
            place_men,
            place_women,
            pop_men: totals[index].0,
            pop_women: totals[index].1,
            women_per_man_pm: rules
                .birth_rules
                .women_per_man(&pop.culture, &pop.religion, law_enforced)
                .ok_or_else(fail)?,
            annual_rate_pm: *rules
                .birth_rules
                .base_pm_year
                .get(&pop.kind)
                .ok_or_else(fail)?,
            factors_pm: [
                curve("births_food", u64::from(pop.consumption.necessities_pm))?,
                births::held_factor(food_days(rules, place, index)?),
                curve(
                    "births_crowding",
                    fill.pops
                        .get(index)
                        .ok_or_else(fail)?
                        .crowding_pm
                        .unwrap_or(1000),
                )?,
                BigRational::from_integer(BigInt::from(crate::curve_value_signed(
                    satisfaction,
                    i64::from(pop.consumption.satisfaction),
                )?)),
                curve("births_literacy", u64::from(pop.literacy_pm))?,
                BigRational::from_integer(rules.birth_rules.culture_pm.into()),
                BigRational::from_integer(rules.birth_rules.religion_pm.into()),
            ],
        };
        let expected = births::daily_expectation(&inputs).ok_or_else(fail)?;
        let mut next = pop.delivery_plan.clone();
        if !next.plan_exact(&expected) {
            return Err(fail());
        }
        plans.push(next);
    }
    for (pop, plan) in place.pops.iter_mut().zip(plans) {
        pop.delivery_plan = plan;
    }
    Ok(())
}
