//! Food targets.

use super::{
    BTreeMap, DataError, PlaceState, PopState, Rules, building_supply_protection, culture_goods,
    diet_classes, food_energy, largest_remainder, missing_data, pop_market_holding,
    resolve_owner_shares_for, spoilage,
};

/// A place's yearly units of a food: the sum of its pops' amounts, which the start's orders
/// (`projected_pop_order_units`) are built from.
#[cfg(test)]
pub(super) fn projected_buy_units(
    rules: &Rules,
    pops: &[PopState],
    good_id: &str,
) -> Result<u128, DataError> {
    let good_index = rules
        .goods
        .iter()
        .position(|good| good.id == good_id)
        .ok_or_else(|| missing_data(format!("goods.{good_id}"), "definition is missing"))?;
    let mut total = 0_u128;
    for pop in pops {
        total = total
            .checked_add(projected_pop_food_units(rules, pop, good_index)?)
            .ok_or_else(|| missing_data("projection".to_owned(), "diet demand sum overflow"))?;
    }
    Ok(total)
}

/// The whole units of a food one pop's diet asks for in a year, rounded down.
fn projected_pop_food_units(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("projection".to_owned(), "good index is outside rules"))?;
    if good.kcal == 0 {
        return Ok(0);
    }
    let shares = rules
        .diet_profiles
        .get(&pop.kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing"))?;
    if shares
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        let people = pop
            .workers
            .checked_add(pop.dependents)
            .ok_or_else(|| missing_data("projection".into(), "population sum overflow"))?;
        return default_class_food_orders(rules, shares, people, 365)?
            .get(good_index)
            .copied()
            .ok_or_else(|| missing_data("projection".into(), "good index is outside rules"));
    }
    let normalized = normalized_diet_shares(rules, shares)?;
    let share = normalized.get(good_index).copied().unwrap_or(0);
    if share == 0 {
        return Ok(0);
    }
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".to_owned(), "population sum overflow"))?;
    let numerator = u128::from(people)
        .checked_mul(365)
        .and_then(|value| value.checked_mul(2400))
        .and_then(|value| value.checked_mul(u128::from(share)))
        .ok_or_else(|| missing_data("projection".to_owned(), "diet demand overflow"))?;
    let denominator = 1000_u128
        .checked_mul(u128::from(good.kcal))
        .ok_or_else(|| missing_data("projection".to_owned(), "diet denominator overflow"))?;
    Ok(numerator / denominator)
}

/// The whole units of a good one pop orders for a year when the opening places levels: the larger
/// of its food amount and its comfort amount, as the live market takes the larger within a pop.
#[cfg(test)]
pub(super) fn projected_pop_order_units(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
) -> Result<u128, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".to_owned(), "population sum overflow"))?;
    let food = projected_pop_food_units(rules, pop, good_index)?;
    let comfort = tier_target_units_for_days(rules, &pop.kind, people, good_index, 1, 365)?.max(
        tier_target_units_for_days(rules, &pop.kind, people, good_index, 2, 365)?,
    );
    Ok(food.max(comfort))
}

/// Compute the complete yearly order once, sharing a class allocation across goods.
pub(super) fn projected_pop_orders(rules: &Rules, pop: &PopState) -> Result<Vec<u128>, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("projection".into(), "population sum overflow"))?;
    let profile = rules
        .diet_profiles
        .get(&pop.kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing"))?;
    let class_food = if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        Some(default_class_food_orders(rules, profile, people, 365)?)
    } else {
        None
    };
    (0..rules.goods.len())
        .map(|index| {
            let food = if let Some(food) = &class_food {
                food[index]
            } else {
                projected_pop_food_units(rules, pop, index)?
            };
            let comfort = tier_target_units_for_days(rules, &pop.kind, people, index, 1, 365)?.max(
                tier_target_units_for_days(rules, &pop.kind, people, index, 2, 365)?,
            );
            Ok(food.max(comfort))
        })
        .collect()
}

pub(super) fn food_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    days: u64,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("market.good".to_owned(), "good index is outside rules"))?;
    if good.kcal == 0 || people == 0 {
        return Ok(0);
    }
    let profile = rules
        .diet_profiles
        .get(pop_kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{pop_kind}"), "profile is missing"))?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        return default_class_food_orders(rules, profile, people, days)?
            .get(good_index)
            .copied()
            .ok_or_else(|| missing_data("market.good".into(), "good index is outside rules"));
    }
    let shares = normalized_diet_shares(rules, profile)?;
    let share = u128::from(shares[good_index]);
    if share == 0 {
        return Ok(0);
    }
    let need = u128::from(people)
        .checked_mul(2400)
        .ok_or_else(|| missing_data("market.need".to_owned(), "daily need overflow"))?;
    let numerator = share
        .checked_mul(need)
        .and_then(|value| value.checked_mul(u128::from(days)))
        .ok_or_else(|| {
            missing_data("market.food_target".to_owned(), "target numerator overflow")
        })?;
    let denominator = 1000_u128
        .checked_mul(u128::from(good.kcal))
        .ok_or_else(|| {
            missing_data(
                "market.food_target".to_owned(),
                "target denominator overflow",
            )
        })?;
    let whole = numerator / denominator;
    whole
        .checked_add(u128::from(numerator % denominator != 0))
        .ok_or_else(|| missing_data("market.food_target".to_owned(), "target units overflow"))
}

pub(super) fn default_class_food_orders(
    rules: &Rules,
    profile: &BTreeMap<String, u16>,
    people: u64,
    days: u64,
) -> Result<Vec<u128>, DataError> {
    let fail = || missing_data("market.food".into(), "invalid class projection or overflow");
    let total = u128::from(people)
        .checked_mul(u128::from(days))
        .and_then(|kcal| kcal.checked_mul(2400))
        .ok_or_else(fail)?;
    let knowledge = vec![
        diet_classes::Knowledge {
            known: true,
            present: false,
            factor_pm: 1000
        };
        rules.goods.len()
    ];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let prepared = diet_classes::prepare_diet(rules, profile, &knowledge, &prices, total, 0, 1000)
        .ok_or_else(fail)?;
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let limits = rules
        .goods
        .iter()
        .map(|good| u128::from(good.pop_limit_milli) * u128::from(people) / 1000)
        .collect::<Vec<_>>();
    diet_classes::orders_without_trials(&kcal, &limits, &prepared.entries).ok_or_else(fail)
}

pub(super) fn tier_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    tier: usize,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("market.good".into(), "good index is outside rules"))?;
    let days = spoilage::keep_days(good.spoil_ppm)
        .ok_or_else(|| missing_data("market.good".into(), "invalid spoilage rate"))?
        .map_or(240, |keep| u128::from(keep).min(240));
    tier_target_units_for_days(rules, pop_kind, people, good_index, tier, days)
}

/// A comfort tier's target units for `days` of the pop's need.
pub(super) fn tier_target_units_for_days(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
    tier: usize,
    days: u128,
) -> Result<u128, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("market.good".to_owned(), "good index is outside rules"))?;
    let pop_type = rules
        .pop_types
        .iter()
        .find(|pop| pop.id == pop_kind)
        .ok_or_else(|| {
            missing_data(
                format!("pop_types.{pop_kind}"),
                "population type is missing",
            )
        })?;
    let (tier_name, expectation, value) = match tier {
        1 => (
            "niceties",
            pop_type.niceties_expectation_pm,
            good.niceties_centi,
        ),
        2 => (
            "luxuries",
            pop_type.luxuries_expectation_pm,
            good.luxuries_centi,
        ),
        _ => {
            return Err(missing_data(
                "market.tier".to_owned(),
                "tier index must be 1 or 2",
            ));
        }
    };
    let share = rules
        .comfort_profiles
        .get(pop_kind)
        .and_then(|profile| profile.get(tier_name))
        .and_then(|shares| {
            shares.get(&good.id).or_else(|| {
                // A class's share is ordered as its first member at the rules' prices (CK-729).
                let (class, share) = shares
                    .iter()
                    .find(|(class, _)| good.category_supplied(class, 1) > 0)?;
                let members = crate::meal_energy::class_burning_order(rules, class, &[]);
                (members.first()?.0 == good_index).then_some(share)
            })
        })
        .copied()
        .unwrap_or(0);
    if expectation == 0 || share == 0 || value == 0 || people == 0 {
        return Ok(0);
    }
    let need = u128::from(people)
        .checked_mul(100)
        .ok_or_else(|| missing_data("market.need".to_owned(), "daily need overflow"))?;
    if days < 240 {
        let numerator = need
            .checked_mul(u128::from(expectation))
            .and_then(|n| n.checked_mul(days))
            .and_then(|n| n.checked_mul(u128::from(share)))
            .ok_or_else(|| missing_data("market.tier_want".into(), "want numerator overflow"))?;
        let denominator = 1_000_000_u128
            .checked_mul(u128::from(value))
            .ok_or_else(|| missing_data("market.tier_want".into(), "want denominator overflow"))?;
        return Ok(numerator / denominator + u128::from(numerator % denominator != 0));
    }
    let tier_target = u128::from(expectation)
        .checked_mul(need)
        .and_then(|target| target.checked_mul(days))
        .ok_or_else(|| missing_data("market.tier_target".to_owned(), "target overflow"))?
        / 1000;
    let numerator = u128::from(share)
        .checked_mul(tier_target)
        .ok_or_else(|| missing_data("market.tier_want".to_owned(), "want numerator overflow"))?;
    let denominator = 1000_u128
        .checked_mul(u128::from(value))
        .ok_or_else(|| missing_data("market.tier_want".to_owned(), "want denominator overflow"))?;
    let whole = numerator / denominator;
    whole
        .checked_add(u128::from(numerator % denominator != 0))
        .ok_or_else(|| missing_data("market.tier_want".to_owned(), "want units overflow"))
}

/// A pop's target for a good: the larger of its 240-day food target and its comfort target.
#[cfg(test)]
pub(super) fn pop_target_units(
    rules: &Rules,
    pop_kind: &str,
    people: u64,
    good_index: usize,
) -> Result<u128, DataError> {
    let target = food_target_units(rules, pop_kind, people, good_index, 240)?;
    let comfort_target = tier_target_units(rules, pop_kind, people, good_index, 1)?
        .max(tier_target_units(rules, pop_kind, people, good_index, 2)?);
    Ok(target.max(comfort_target))
}

pub(super) fn food_target_components(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<(u128, Vec<u128>, u64), DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("market.pop".into(), "unknown pop"))?;
    let burn = food_energy::household_burn(rules, place, pop_index)
        .ok_or_else(|| missing_data("market.food".into(), "invalid cohort"))?
        .total;
    let all_home = if burn == 0 {
        food_energy::all_home_burn(rules, place, pop_index)
            .ok_or_else(|| missing_data("market.food".into(), "invalid home cohort"))?
    } else {
        burn
    };
    let overflow = || missing_data("market.food".into(), "food target overflow");
    let expected = pop
        .consumption
        .food_history
        .net_expected_kcal(&pop.consumption.food_out_history)
        .checked_add(
            i128::try_from(
                food_energy::inbound_kcal(rules, place, pop_index)
                    .ok_or_else(|| missing_data("market.food".into(), "invalid inbound cargo"))?,
            )
            .map_err(|_| overflow())?,
        )
        .ok_or_else(overflow)?;
    let target = food_energy::household_target(&rules.food_energy, burn, all_home, expected)
        .ok_or_else(|| missing_data("market.food".into(), "invalid target"))?;
    // Each good's other held energy in whole kcal: its pantry, and the pop's share (in thousandths) of the communal
    // stocks, rounded once.
    let mut shared = vec![0_u128; rules.goods.len()];
    let mut buildings = place.buildings.clone();
    let (_, protected) = building_supply_protection(rules, place, &place.prices_milli)?;
    for index in 0..buildings.len() {
        let owners = resolve_owner_shares_for(&place.pops, &mut buildings, index)?;
        let communal = buildings[index]
            .storehouse_accounts
            .as_ref()
            .map_or(&buildings[index].stock, |accounts| &accounts.communal);
        if communal.len() != rules.goods.len() {
            return Err(missing_data(
                "market.food".into(),
                "building stock dimension mismatch",
            ));
        }
        for (good_index, (good, &stock)) in rules.goods.iter().zip(communal).enumerate() {
            let stock = stock.saturating_sub(protected[index][good_index]);
            shared[good_index] = u128::from(stock)
                .checked_mul(u128::from(good.kcal))
                .and_then(|kcal| kcal.checked_mul(u128::from(owners[pop_index])))
                .and_then(|kcal| shared[good_index].checked_add(kcal))
                .ok_or_else(overflow)?;
        }
    }
    let other = shared
        .iter()
        .enumerate()
        .map(|(i, &milli)| {
            let rounded = food_energy::nearest(i128::try_from(milli).ok()?, 1000)?;
            u128::try_from(rounded).ok()?.checked_add(u128::from(
                pop.consumption.pantry_kcal.get(i).copied().unwrap_or(0),
            ))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(overflow)?;
    Ok((target, other, if burn == 0 { all_home } else { burn }))
}

pub(super) fn live_food_targets(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<Vec<u128>, DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("market.pop".into(), "unknown pop"))?;
    let profile = rules
        .diet_profiles
        .get(&pop.kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing"))?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        let culture = vec![
            culture_goods::CultureGood {
                known: true,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ];
        return live_class_food_targets(
            rules,
            place,
            pop_index,
            &culture,
            &vec![false; rules.goods.len()],
        );
    }
    let shares = normalized_diet_shares(rules, profile)?;
    let (target, other, daily) = food_target_components(rules, place, pop_index)?;
    direct_food_targets(rules, &shares, target, &other, daily)
}

/// The whole units of each good a pop wants of a diet of direct goods (CK-538 rules 3, 18 and 19): the kcal target
/// shared among the goods by their shares by the largest remainder, each held to its keep days' allowance, which is
/// kept exact up to the one rounding up to a whole unit, less what is already held.
pub(super) fn direct_food_targets(
    rules: &Rules,
    shares: &[u64],
    target: u128,
    other: &[u128],
    daily: u64,
) -> Result<Vec<u128>, DataError> {
    let overflow = || missing_data("market.food".into(), "target overflow");
    let weights = rules
        .goods
        .iter()
        .zip(shares)
        .map(|(good, &share)| if good.kcal == 0 { 0 } else { u128::from(share) })
        .collect::<Vec<_>>();
    let parts = diet_classes::share_out(target, &weights).ok_or_else(overflow)?;
    rules
        .goods
        .iter()
        .enumerate()
        .map(|(i, good)| {
            if good.kcal == 0 || shares[i] == 0 {
                return Ok(0);
            }
            let mut share_target = parts[i];
            if let Some(days) = spoilage::keep_days(good.spoil_ppm)
                .ok_or_else(|| missing_data("market.food".into(), "invalid spoilage rate"))?
                && days < 366
            {
                let units = u128::from(daily)
                    .checked_mul(u128::from(shares[i]))
                    .and_then(|kcal| kcal.checked_mul(u128::from(days)))
                    .ok_or_else(overflow)?
                    .div_ceil(
                        1000_u128
                            .checked_mul(u128::from(good.kcal))
                            .ok_or_else(overflow)?,
                    );
                share_target = share_target.min(
                    units
                        .checked_mul(u128::from(good.kcal))
                        .ok_or_else(overflow)?,
                );
            }
            Ok(share_target
                .saturating_sub(other[i])
                .div_ceil(u128::from(good.kcal)))
        })
        .collect()
}

/// The live food targets for a cultural profile and this snapshot's presence signals.
///
/// # Errors
/// Rejects missing profile data, invalid populations, and arithmetic overflow.
pub fn live_food_targets_cultured(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
) -> Result<Vec<u128>, DataError> {
    let fail = || {
        missing_data(
            "market.food".into(),
            "invalid cultural target or arithmetic overflow",
        )
    };
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let profile = rules.diet_profiles.get(&pop.kind).ok_or_else(fail)?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        return live_class_food_targets(rules, place, pop_index, culture, present);
    }
    let rows = culture_goods::profile_rows(rules, profile, culture, present).ok_or_else(fail)?;
    let has_trial = rows.iter().any(|row| {
        !row.known && row.present && row.share_pm > 0 && rules.goods_foundation.trial_pm > 0
    });
    if profile.keys().any(|id| {
        rules.goods.iter().find(|good| &good.id == id).is_some_and(
            |good| matches!(spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < 366),
        )
    }) {
        return live_class_food_targets(rules, place, pop_index, culture, present);
    }
    let shares = culture_goods::known_shares(&rows).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let (total, other, _daily_burn) = food_target_components(rules, place, pop_index)?;
    let nominal = culture_goods::targets(total, &rows, rules.goods_foundation.trial_pm, wealth)
        .ok_or_else(fail)?;
    let mut direct = vec![0_u128; rules.goods.len()];
    let mut selected = Vec::new();
    let mut exact_rows = Vec::new();
    let mut all_held = 0_u128;
    for (index, good) in rules.goods.iter().enumerate() {
        if good.kcal == 0 {
            continue;
        }
        let held_units = pop_market_holding(place, pop_index, index)?;
        let held = other[index]
            .checked_add(
                held_units
                    .checked_mul(u128::from(good.kcal))
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        all_held = all_held.checked_add(held).ok_or_else(fail)?;
        let target = nominal[index].saturating_sub(other[index]);
        direct[index] = target.div_ceil(u128::from(good.kcal));
        selected.push((index, held_units));
        exact_rows.push(culture_goods::FoodRow {
            target_kcal: nominal[index],
            held_kcal: held,
            unit_kcal: good.kcal,
            share_ppm: u32::try_from(shares[index]).map_err(|_| fail())?,
            trial: !rows[index].known && rows[index].present && rows[index].share_pm > 0,
        });
    }
    if !has_trial {
        return Ok(direct);
    }
    let room = total.saturating_sub(all_held);
    let orders = culture_goods::joint_food_orders(room, &exact_rows).ok_or_else(fail)?;
    for ((index, held), order) in selected.into_iter().zip(orders) {
        direct[index] = if order == 0 {
            direct[index].min(held)
        } else {
            held.checked_add(order).ok_or_else(fail)?
        };
    }
    Ok(direct)
}

#[expect(
    clippy::too_many_lines,
    reason = "This operation validates or settles its related holdings together. "
)]
fn live_class_food_targets(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
) -> Result<Vec<u128>, DataError> {
    let fail = || {
        missing_data(
            "market.food".into(),
            "invalid class target or arithmetic overflow",
        )
    };
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let profile = rules.diet_profiles.get(&pop.kind).ok_or_else(fail)?;
    if culture.len() != rules.goods.len() || present.len() != rules.goods.len() {
        return Err(fail());
    }
    let knowledge = culture
        .iter()
        .zip(present)
        .map(|(good, &present)| diet_classes::Knowledge {
            known: good.known,
            present,
            factor_pm: good.factor_pm,
        })
        .collect::<Vec<_>>();
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let (total, other, daily_burn) = food_target_components(rules, place, pop_index)?;
    let prepared = diet_classes::prepare_diet(
        rules,
        profile,
        &knowledge,
        &place.prices_milli,
        total,
        rules.goods_foundation.trial_pm,
        wealth,
    )
    .ok_or_else(fail)?;
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let held = (0..rules.goods.len())
        .map(|index| pop_market_holding(place, pop_index, index))
        .collect::<Result<Vec<_>, _>>()?;
    let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
    let limits = rules
        .goods
        .iter()
        .map(|good| u128::from(good.pop_limit_milli) * u128::from(people) / 1000)
        .collect::<Vec<_>>();
    let assignment =
        diet_classes::assign_held_with_other(&kcal, &held, &other, &limits, &prepared.entries)
            .ok_or_else(fail)?;
    let orders = if prepared.targets.trials.is_empty() {
        let daily = diet_classes::daily_entry_use(
            u128::from(daily_burn),
            &prepared.weights,
            &knowledge,
            rules.goods_foundation.trial_pm,
            wealth,
        )
        .ok_or_else(fail)?;
        let rates = rules
            .goods
            .iter()
            .map(|good| good.spoil_ppm)
            .collect::<Vec<_>>();
        diet_classes::orders_with_keep_days(&kcal, &rates, &assignment.limits, &daily, &assignment)
    } else {
        let input = diet_classes::FoodConversion {
            total,
            kcal: &kcal,
            held: &held,
            other_kcal: &other,
            person_limits: &limits,
            entries: &prepared.entries,
            trials: &prepared.targets.trials,
        };
        let rates = rules
            .goods
            .iter()
            .map(|good| good.spoil_ppm)
            .collect::<Vec<_>>();
        if prepared
            .weights
            .iter()
            .flat_map(|entry| &entry.members)
            .any(|&good| matches!(spoilage::keep_days(rates[good]), Some(Some(days)) if days < 366))
        {
            let daily = diet_classes::daily_entry_use(
                u128::from(daily_burn),
                &prepared.weights,
                &knowledge,
                rules.goods_foundation.trial_pm,
                wealth,
            )
            .ok_or_else(fail)?;
            diet_classes::trial_orders_with_keep_days(&input, &prepared, &rates, &daily)
        } else {
            diet_classes::convert_food(&input)
        }
    }
    .ok_or_else(fail)?;
    let mut targets = orders;
    for row in assignment.assigned {
        for (target, amount) in targets.iter_mut().zip(row) {
            *target = target.checked_add(amount).ok_or_else(fail)?;
        }
    }
    for trial in &prepared.targets.trials {
        let good = trial.good;
        let shortfall = trial.shortfall.saturating_sub(other[good]);
        let units = shortfall.div_ceil(u128::from(kcal[good])).min(held[good]);
        targets[good] = targets[good].checked_add(units).ok_or_else(fail)?;
    }
    Ok(targets)
}

pub(super) fn normalized_diet_shares(
    rules: &Rules,
    shares: &BTreeMap<String, u16>,
) -> Result<Vec<u64>, DataError> {
    let weights = rules
        .goods
        .iter()
        .map(|good| u64::from(shares.get(&good.id).copied().unwrap_or(0)))
        .collect::<Vec<_>>();
    largest_remainder(1000, &weights)
        .map_err(|problem| missing_data("diet profile".to_owned(), problem))
}
