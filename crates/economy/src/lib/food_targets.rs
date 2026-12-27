//! Food targets.

#[cfg(test)]
use super::resolved_owner_shares_readonly;
use super::{
    BTreeMap, DataError, PlaceState, PopState, Rules, building_supply_protection, culture_goods,
    diet_classes, food_energy, largest_remainder, missing_data, pop_market_holding, spoilage,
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

pub(crate) struct PlaceFoodShares {
    protected: Vec<Vec<u64>>,
    owners: super::ownership_shares::ReadonlyMemo,
}

impl PlaceFoodShares {
    pub(crate) fn get_or_init<'a>(
        slot: &'a mut Option<Self>,
        rules: &Rules,
        place: &PlaceState,
    ) -> Result<&'a mut Self, DataError> {
        if slot.is_none() {
            let (_, protected) = building_supply_protection(rules, place, &place.prices_milli)?;
            let owners =
                super::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
            *slot = Some(Self { protected, owners });
        }
        Ok(slot.as_mut().expect("initialized above"))
    }

    fn owners_for(&mut self, place: &PlaceState, index: usize) -> Result<&[u64], DataError> {
        super::ownership_shares::resolved_owner_shares_cached(place, index, &mut self.owners)
    }
}

#[cfg(test)]
pub(super) fn food_target_components(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<(u128, Vec<u128>, u64), DataError> {
    let mut shares_slot = None;
    food_target_components_with_shares(rules, place, pop_index, &mut shares_slot)
}

pub(crate) fn food_target_components_with_shares(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    shares_slot: &mut Option<PlaceFoodShares>,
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
    let daily = if burn == 0 { all_home } else { burn };
    // Each good's other held energy in whole kcal: its pantry, and the pop's share (in thousandths) of the communal
    // stocks, rounded once. Initialize building protection and per-building owner shares lazily at this exact point
    // so validation and error precedence match the uncached path.
    let mut shared = vec![0_u128; rules.goods.len()];
    let shares_ctx = PlaceFoodShares::get_or_init(shares_slot, rules, place)?;
    for (index, building) in place.buildings.iter().enumerate() {
        let owner_share = shares_ctx.owners_for(place, index)?[pop_index];
        let communal = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        if communal.len() != rules.goods.len() {
            return Err(missing_data(
                "market.food".into(),
                "building stock dimension mismatch",
            ));
        }
        for (good_index, (good, &stock)) in rules.goods.iter().zip(communal).enumerate() {
            let stock = stock.saturating_sub(shares_ctx.protected[index][good_index]);
            shared[good_index] = u128::from(stock)
                .checked_mul(u128::from(good.kcal))
                .and_then(|kcal| kcal.checked_mul(u128::from(owner_share)))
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
    Ok((target, other, daily))
}

pub(crate) fn live_food_targets_with_shares(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    shares_slot: &mut Option<PlaceFoodShares>,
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
        return live_class_food_targets_with_shares(
            rules,
            place,
            pop_index,
            &culture,
            &vec![false; rules.goods.len()],
            shares_slot,
        );
    }
    let shares = normalized_diet_shares(rules, profile)?;
    let (target, other, daily) =
        food_target_components_with_shares(rules, place, pop_index, shares_slot)?;
    direct_food_targets(rules, &shares, target, &other, daily)
}

pub(super) fn live_food_targets(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<Vec<u128>, DataError> {
    let mut shares_slot = None;
    live_food_targets_with_shares(rules, place, pop_index, &mut shares_slot)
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
    let mut shares_slot = None;
    live_food_targets_cultured_with_shares(
        rules,
        place,
        pop_index,
        culture,
        present,
        &mut shares_slot,
    )
}

pub(crate) fn live_food_targets_cultured_with_shares(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
    shares_slot: &mut Option<PlaceFoodShares>,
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
        return live_class_food_targets_with_shares(
            rules,
            place,
            pop_index,
            culture,
            present,
            shares_slot,
        );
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
        return live_class_food_targets_with_shares(
            rules,
            place,
            pop_index,
            culture,
            present,
            shares_slot,
        );
    }
    let shares = culture_goods::known_shares(&rows).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let (total, other, _daily_burn) =
        food_target_components_with_shares(rules, place, pop_index, shares_slot)?;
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
fn live_class_food_targets_with_shares(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
    shares_slot: &mut Option<PlaceFoodShares>,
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
    let (total, other, daily_burn) =
        food_target_components_with_shares(rules, place, pop_index, shares_slot)?;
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

#[cfg(test)]
mod parity_tests {
    use super::*;

    #[test]
    fn lazy_food_shares_match_direct_paths_and_preserve_ruin_ownership_and_errors() {
        let rules = crate::fixtures::shipped();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 0);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[oats] = 25;
        place.pops[0].stock[oats] = 10;
        // Add a stocked collapsed ruin with two equal ruin owners and a chained storehouse.
        let ruin = crate::swap_tests::add_building(&rules, &mut place, "farm", 0);
        place.buildings[ruin].condition.ruins_only = true;
        place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 500), (1, 500)]);
        place.buildings[ruin].stock[oats] = 40;
        let store = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 0);
        place.buildings[store].stock[oats] = 20;
        crate::tests::prepare_test_people(&mut place);

        // `resolved_owner_shares_readonly` must match `resolve_owner_shares` on every building,
        // including stocked ruins and chained storehouses.
        let mut resolved_copy = place.clone();
        for index in 0..place.buildings.len() {
            let expected = crate::resolve_owner_shares(&mut resolved_copy, index).unwrap();
            let (actual, abandoned) = resolved_owner_shares_readonly(&place, index).unwrap();
            assert_eq!(actual, expected);
            assert_eq!(abandoned, resolved_copy.buildings[index].abandoned);
        }
        assert_eq!(
            resolved_owner_shares_readonly(&place, ruin).unwrap().0,
            vec![500, 500, 0]
        );

        let mut shares_slot = None;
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
        let present = vec![true; rules.goods.len()];
        for pop_index in 0..place.pops.len() {
            assert_eq!(
                live_food_targets_with_shares(&rules, &place, pop_index, &mut shares_slot).unwrap(),
                live_food_targets(&rules, &place, pop_index).unwrap()
            );
            assert_eq!(
                live_food_targets_cultured_with_shares(
                    &rules,
                    &place,
                    pop_index,
                    &culture,
                    &present,
                    &mut shares_slot,
                )
                .unwrap(),
                live_food_targets_cultured(&rules, &place, pop_index, &culture, &present).unwrap()
            );
        }

        // Error precedence: missing employment entry must fail with `market.food` ("invalid cohort")
        // before ownership resolution (`ownership`).
        let mut bad_emp = place.clone();
        bad_emp.buildings[farm].employment.pop();
        let err = live_food_targets(&rules, &bad_emp, 2).unwrap_err();
        assert_eq!(err.entry, "market.food");
        assert_eq!(err.problem, "invalid cohort");
        let err_cultured =
            live_food_targets_cultured(&rules, &bad_emp, 2, &culture, &present).unwrap_err();
        assert_eq!(err_cultured, err);

        // Malformed building stock must still fail in `trial_target_goods`.
        let mut bad_stock = place.clone();
        bad_stock.buildings[ruin].level_records.clear();
        bad_stock.buildings[ruin].stock.pop();
        let err_stock =
            crate::culture_targets::trial_target_goods(&rules, &bad_stock, 0, &culture, &present)
                .unwrap_err();
        assert_eq!(err_stock.entry, "market.food");
        assert_eq!(err_stock.problem, "building stock dimension mismatch");
    }

    #[test]
    fn chained_unowned_storehouses_memoize_without_exponential_blowup() {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 3);
        // 25 initially unowned, unstaffed storehouses resolve in strictly O(N) calls (one per
        // building) via cumulative `served_prefix`, with zero predecessor revisits or clones.
        for _ in 0..25 {
            crate::swap_tests::add_building(&rules, &mut place, "storehouse", 0);
        }
        crate::tests::prepare_test_people(&mut place);
        let mut resolved_copy = place.clone();
        let mut memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        for index in 0..place.buildings.len() {
            let expected = crate::resolve_owner_shares(&mut resolved_copy, index).unwrap();
            let actual =
                crate::ownership_shares::resolved_owner_shares_cached(&place, index, &mut memo)
                    .unwrap();
            assert_eq!(actual, expected.as_slice());
            let (standalone, abandoned) = resolved_owner_shares_readonly(&place, index).unwrap();
            assert_eq!(standalone, expected);
            assert_eq!(abandoned, resolved_copy.buildings[index].abandoned);
        }
        assert_eq!(
            memo.resolutions,
            place.buildings.len(),
            "shared traversal must resolve each building at most once"
        );
        let ctx = food_energy::PlaceFoodContext::new(&rules, &place).unwrap();
        let mut shares_slot = None;
        for pop_index in 0..place.pops.len() {
            assert_eq!(
                live_food_targets_with_shares(&rules, &place, pop_index, &mut shares_slot).unwrap(),
                live_food_targets(&rules, &place, pop_index).unwrap()
            );
            assert!(ctx.held_kcal(&rules, &place, pop_index).is_some());
        }
        assert_eq!(
            shares_slot.as_ref().unwrap().owners.resolutions,
            place.buildings.len(),
            "PlaceFoodShares must resolve each building at most once across all pops"
        );
        // Market traversal (`OwnershipRead::Existing`) must also stay O(N) on storehouse chains.
        let mut market_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        crate::ownership_shares::owner_shares_readonly_all_into(
            &place,
            crate::ownership_shares::OwnershipRead::Existing,
            &mut market_memo,
        )
        .unwrap();
        assert_eq!(
            market_memo.resolutions,
            place.buildings.len(),
            "market Existing traversal must resolve each building at most once"
        );
        let market_entries = market_memo.into_entries();
        assert_eq!(
            market_entries,
            crate::ownership_shares::owner_shares_readonly_all(&place).unwrap()
        );
    }
}
