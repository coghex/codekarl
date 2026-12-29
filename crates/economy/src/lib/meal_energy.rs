//! Meal energy, non-food consumption and household need balances.

use super::{
    DailyConsumptionLedger, DataError, Good, PlaceState, PopHousing, PopState, Rules,
    add_daily_good, contracts, credit_benefits, culture_goods, drift_value, food_energy,
    missing_data, spoilage,
};
use std::collections::BTreeMap;

struct EnergyNeeds {
    necessities: u16,
    surplus_niceties: u16,
}

#[expect(
    clippy::too_many_arguments,
    reason = "The meal, housing and fuel are read together for necessities."
)]
pub(super) fn consume_pop_energy(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    housing: &PopHousing,
    fuel_need: u64,
    fuel_burned: u64,
    latitude_e4: i32,
    month: u8,
    ledger: &mut DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[culture_goods::CultureGood]>,
    locks: &contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
    cache: &mut food_energy::MealPlaceCache,
) -> Result<u16, DataError> {
    let ahead = food_energy::FoodAhead::of(rules, place, pop_index)
        .ok_or_else(|| missing_data("food.ahead".into(), "invalid inbound cargo or date"))?;
    let meal = food_energy::feed_noon_at_prices_in_place(
        rules,
        place,
        pop_index,
        owners,
        allowances,
        &ahead,
        latitude_e4,
        month,
        ledger,
        prices,
        culture,
        locks,
        turn,
        cache,
    )
    .ok_or_else(|| missing_data("food.noon".into(), "invalid food cohort or arithmetic"))?;
    finish_pop_energy_meal(
        rules,
        place,
        pop_index,
        housing,
        fuel_need,
        fuel_burned,
        &meal,
        prices,
        ledger,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Finishing one meal's culture use, necessities and satisfaction uses the same day snapshot."
)]
pub(super) fn finish_pop_energy_meal(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    housing: &PopHousing,
    fuel_need: u64,
    fuel_burned: u64,
    meal: &food_energy::NoonMeal,
    day_prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
) -> Result<u16, DataError> {
    credit_meal(rules, place, pop_index, meal, ledger)?;
    finish_noon_energy(
        rules,
        place,
        pop_index,
        housing,
        fuel_need,
        fuel_burned,
        day_prices,
        ledger,
    )
}

pub(super) fn credit_meal(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    meal: &food_energy::NoonMeal,
    ledger: &mut DailyConsumptionLedger,
) -> Result<(), DataError> {
    std::sync::Arc::make_mut(&mut ledger.cell_energy)
        .insert((place.id.clone(), pop_index), meal.cells.clone());
    for (index, (&kcal, good)) in meal.eaten_by_good.iter().zip(&rules.goods).enumerate() {
        if kcal == 0 {
            continue;
        }
        let units = culture_goods::food_used_thousandths(kcal, good.kcal)
            .ok_or_else(|| missing_data("culture_goods.used_year".into(), "invalid food use"))?;
        let total = ledger
            .culture_used
            .entry((place.pops[pop_index].culture.clone(), index))
            .or_default();
        *total = total
            .checked_add(units)
            .ok_or_else(|| missing_data("culture_goods.used_year".into(), "use overflow"))?;
    }
    if meal.salt_used_milli > 0 {
        let salt = rules
            .goods
            .iter()
            .position(|good| good.id == "sea_salt")
            .ok_or_else(|| missing_data("goods.sea_salt".into(), "salt is missing"))?;
        let total = ledger
            .culture_used
            .entry((place.pops[pop_index].culture.clone(), salt))
            .or_default();
        *total = total
            .checked_add(u128::from(meal.salt_used_milli))
            .ok_or_else(|| missing_data("culture_goods.used_year".into(), "salt use overflow"))?;
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "The necessities' parts and the day's prices are read together after a meal."
)]
pub(super) fn finish_noon_energy(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    housing: &PopHousing,
    fuel_need: u64,
    fuel_burned: u64,
    day_prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
) -> Result<u16, DataError> {
    let size = place.pops[pop_index]
        .workers
        .checked_add(place.pops[pop_index].dependents)
        .ok_or_else(|| missing_data("pop.size".into(), "population overflow"))?
        .saturating_sub(place.trade.away(pop_index));
    if size == 0 {
        return Ok(1000);
    }
    let food = place.pops[pop_index].consumption.food_part_pm;
    let fuel = if fuel_need == 0 {
        1000
    } else {
        u16::try_from((u128::from(fuel_burned) * 1000 / u128::from(fuel_need)).min(1000))
            .expect("fuel is capped")
    };
    let housed = housing
        .basic
        .checked_add(housing.makeshift)
        .ok_or_else(|| missing_data("food.housing".into(), "housing overflow"))?;
    let shelter = if housed == 0 {
        0
    } else {
        u16::try_from(
            ((u128::from(housing.basic) * 2 + u128::from(housing.makeshift)) * 500
                / u128::from(housed))
            .min(1000),
        )
        .expect("shelter is capped")
    };
    let parts = [
        food,
        fuel,
        place.pops[pop_index].clothing_state.condition_pm,
        shelter,
    ];
    place.pops[pop_index].consumption.necessity_parts_pm = parts;
    let necessities = food_energy::necessities(&rules.food_energy, parts)
        .and_then(|value| u16::try_from(value.to_integer()).ok())
        .ok_or_else(|| missing_data("food.necessities".into(), "invalid parts"))?;
    let consumption = &place.pops[pop_index].consumption;
    let surplus_niceties = if consumption.last_food_burn == 0 {
        0
    } else {
        food_energy::surplus_niceties_pm(consumption.last_food_eaten, consumption.last_food_burn)
            .ok_or_else(|| missing_data("food.niceties".into(), "invalid meal"))?
    };
    finish_pop_consumption(
        rules,
        place,
        pop_index,
        day_prices,
        ledger,
        size,
        u128::from(size) * 100,
        food,
        Some(EnergyNeeds {
            necessities,
            surplus_niceties,
        }),
    )
}

/// Whether homes burn a good a little each day: by a row of its own in the table, or by the row of a class it belongs to.
pub(crate) fn burned_daily(rules: &Rules, good: &Good) -> bool {
    rules
        .ticking_rates_million
        .keys()
        .any(|key| *key == good.id || good.category_supplied(key, 1) > 0)
}

/// The members of a class burned daily with what a unit supplies, in thousandths: the cheapest for its supply first, on a tie the one
/// that supplies less, then the rules' order (CK-728). A good without a price here has the rules' price.
pub(crate) fn class_burning_order(
    rules: &Rules,
    class: &str,
    prices_milli: &[u64],
) -> Vec<(usize, u128)> {
    let price = |index: usize| {
        prices_milli.get(index).map_or_else(
            || u128::from(rules.goods[index].base_price) * 1000,
            |&price| u128::from(price),
        )
    };
    let mut members = rules
        .goods
        .iter()
        .enumerate()
        .map(|(index, good)| (index, good.category_supplied(class, 1)))
        .filter(|&(_, supply)| supply > 0)
        .collect::<Vec<_>>();
    members.sort_by(|&(a, a_supply), &(b, b_supply)| {
        (price(a) * b_supply)
            .cmp(&(price(b) * a_supply))
            .then(a_supply.cmp(&b_supply))
            .then(a.cmp(&b))
    });
    members
}

/// Burn a day's amount of a class from the members a household holds, in whole units. What no unit met waits for the next day while
/// the household still holds a member; it is then less than a unit of any of them. It is kept at the class's first member.
fn burn_class(
    rules: &Rules,
    pop: &mut PopState,
    (class, rates): (&str, &BTreeMap<String, u64>),
    size: u64,
    day_prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
) -> Result<(), DataError> {
    let rate = rates.get(&pop.kind).copied();
    if rate == Some(0) {
        return Ok(());
    }
    let refused = |reason| missing_data(format!("ticking_rates_million.{class}"), reason);
    let members = class_burning_order(rules, class, day_prices);
    let Some(anchor) = members.iter().map(|&(index, _)| index).min() else {
        return Ok(());
    };
    let holds = |pop: &PopState| members.iter().any(|&(index, _)| pop.stock[index] > 0);
    if !holds(pop) {
        if let Some(owed) = pop.consumption.ticking_carries.get_mut(anchor) {
            *owed = 0;
        }
        return Ok(());
    }
    let rate = rate.ok_or_else(|| {
        missing_data(
            format!("ticking_rates_million.{class}.{}", pop.kind),
            "rate is missing",
        )
    })?;
    let mut due =
        u128::from(size) * u128::from(rate) + u128::from(pop.consumption.ticking_carries[anchor]);
    for &(index, supply) in &members {
        // Supplies are thousandths of the class's unit, the amount due millionths.
        let unit = supply
            .checked_mul(1000)
            .ok_or_else(|| refused("supply overflow"))?;
        let used = u64::try_from(due / unit)
            .unwrap_or(u64::MAX)
            .min(pop.stock[index]);
        if used > 0 {
            burn_units(rules, pop, index, used, ledger)?;
            due -= u128::from(used) * unit;
        }
    }
    pop.consumption.ticking_carries[anchor] = if holds(pop) {
        u64::try_from(due).map_err(|_| refused("tick carry exceeds u64"))?
    } else {
        0
    };
    Ok(())
}

/// Take whole units of a good burned daily out of a household's store and credit its values.
fn burn_units(
    rules: &Rules,
    pop: &mut PopState,
    index: usize,
    used: u64,
    ledger: &mut DailyConsumptionLedger,
) -> Result<(), DataError> {
    let good = &rules.goods[index];
    add_daily_good(&mut ledger.ticked, index, used, "ledger.daily.ticked")?;
    ledger.record_culture_opening(&pop.culture, index, used)?;
    let key = u32::try_from(index)
        .map_err(|_| missing_data("ticking.spoilage".into(), "good index overflow"))?;
    let age = pop.consumption.stock_spoilage.get(key);
    let removed = spoilage::moved_remainder(pop.stock[index], age, used)
        .ok_or_else(|| missing_data("ticking.spoilage".into(), "invalid spoilage age"))?;
    pop.consumption.stock_spoilage.set(key, age - removed);
    pop.stock[index] -= used;
    // Light from a good that is also a fuel leaves the comfort set-aside no greater than the fuel still held (CK-724).
    crate::fuel::debit_comfort_first(rules, pop, index, used);
    credit_benefits(pop, good, used)?;
    for (tier, value) in [
        good.necessities_centi,
        good.niceties_centi,
        good.luxuries_centi,
    ]
    .into_iter()
    .enumerate()
    {
        ledger.ticked_benefits_centi[tier] = ledger.ticked_benefits_centi[tier]
            .checked_add(u128::from(used) * u128::from(value))
            .ok_or_else(|| {
                missing_data(
                    "ledger.daily.ticked_benefits".to_owned(),
                    "benefit total overflow",
                )
            })?;
    }
    Ok(())
}

// Consume non-food goods and update the three slowly moving need tiers after a meal.
#[expect(
    clippy::too_many_arguments,
    reason = "The meal, counters and existing needs balances are updated as one daily pass."
)]
#[expect(
    clippy::too_many_lines,
    reason = "All tier balances and their ledger entries are settled in one transaction."
)]
fn finish_pop_consumption(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    day_prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
    size: u64,
    need: u128,
    actual_intake_pm: u16,
    energy: Option<EnergyNeeds>,
) -> Result<u16, DataError> {
    // The table alone says which goods are burned a little each day; wool, linen and hides have no row (owner ruling, clothing r1).
    for (id, rates) in &rules.ticking_rates_million {
        let Some(index) = rules.goods.iter().position(|good| good.id == *id) else {
            burn_class(
                rules,
                &mut place.pops[pop_index],
                (id, rates),
                size,
                day_prices,
                ledger,
            )?;
            continue;
        };
        if place.pops[pop_index].stock[index] == 0 {
            continue;
        }
        let rate = rates
            .get(&place.pops[pop_index].kind)
            .copied()
            .ok_or_else(|| {
                missing_data(
                    format!("ticking_rates_million.{id}.{}", place.pops[pop_index].kind),
                    "rate is missing",
                )
            })?;
        let pop = &mut place.pops[pop_index];
        let numerator = u128::from(size)
            .checked_mul(u128::from(rate))
            .and_then(|value| {
                value.checked_add(u128::from(
                    pop.consumption
                        .ticking_carries
                        .get(index)
                        .copied()
                        .unwrap_or(0),
                ))
            })
            .ok_or_else(|| {
                missing_data(
                    format!("ticking_rates_million.{id}"),
                    "tick numerator overflow",
                )
            })?;
        let used = u64::try_from(numerator / 1_000_000)
            .map_err(|_| {
                missing_data(
                    format!("ticking_rates_million.{id}"),
                    "tick amount exceeds u64",
                )
            })?
            .min(pop.stock[index]);
        pop.consumption.ticking_carries[index] =
            u64::try_from(numerator % 1_000_000).map_err(|_| {
                missing_data(
                    format!("ticking_rates_million.{id}"),
                    "tick carry exceeds u64",
                )
            })?;
        burn_units(rules, pop, index, used, ledger)?;
    }
    let pop_type = rules
        .pop_types
        .iter()
        .find(|item| item.id == place.pops[pop_index].kind)
        .ok_or_else(|| {
            missing_data(
                format!("pop_types.{}", place.pops[pop_index].kind),
                "definition is missing",
            )
        })?;
    let pop = &mut place.pops[pop_index];
    let need_u64 = u64::try_from(need)
        .map_err(|_| missing_data("needs".to_owned(), "daily need exceeds u64"))?;
    let tiers = [
        &mut pop.consumption.necessities_centi,
        &mut pop.consumption.niceties_centi,
        &mut pop.consumption.luxuries_centi,
    ];
    let mut fulfilment = [0_u16; 3];
    for (index, balance) in tiers.into_iter().enumerate() {
        let taken = (*balance).min(need_u64);
        *balance -= taken;
        ledger.benefits_taken_centi[index] = ledger.benefits_taken_centi[index]
            .checked_add(u128::from(taken))
            .ok_or_else(|| {
                missing_data(
                    "ledger.daily.benefits_taken".to_owned(),
                    "benefit total overflow",
                )
            })?;
        fulfilment[index] = u16::try_from(u128::from(taken) * 1000 / u128::from(need_u64))
            .expect("fulfilment is at most 1000");
    }
    if let Some(energy) = energy {
        let taken = pop.consumption.food_niceties_centi.min(need_u64);
        pop.consumption.food_niceties_centi -= taken;
        ledger.benefits_taken_centi[1] = ledger.benefits_taken_centi[1]
            .checked_add(u128::from(taken))
            .ok_or_else(|| missing_data("needs".into(), "food niceties overflow"))?;
        let food = u16::try_from(u128::from(taken) * 1000 / u128::from(need_u64))
            .expect("fulfilment is at most 1000");
        fulfilment[0] = energy.necessities;
        pop.consumption.nicety_parts_pm =
            [u16::midpoint(energy.surplus_niceties, food), fulfilment[1]];
        fulfilment[1] = u16::try_from(
            (u32::from(energy.surplus_niceties) + u32::from(food) + 2 * u32::from(fulfilment[1]))
                / 4,
        )
        .expect("weighted fulfilment is at most 1000");
    }
    let tier_values = [
        &mut pop.consumption.necessities_pm,
        &mut pop.consumption.niceties_pm,
        &mut pop.consumption.luxuries_pm,
    ];
    for (index, value) in tier_values.into_iter().enumerate() {
        *value = u16::try_from(drift_value(
            i64::from(*value),
            i64::from(fulfilment[index]),
            50,
            1000,
            &mut pop.consumption.drift_carries[index],
            0,
            1000,
        )?)
        .map_err(|_| missing_data("needs".to_owned(), "drifted need exceeds u16"))?;
    }
    let _ = pop_type;
    Ok(actual_intake_pm)
}
