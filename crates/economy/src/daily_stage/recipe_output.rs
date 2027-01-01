//! Reserved recipe output, tool validation, and container allocation.

use super::{BTreeMap, DataError, Rules, daily_production, upkeep};

pub(super) fn valid_tool_factors(tools: &[crate::switching::Fraction], levels: usize) -> bool {
    let low = crate::switching::Fraction::ratio(1, 2);
    let high = crate::switching::Fraction::integer(1);
    tools.len() == levels
        && tools.iter().all(|value| {
            value.cmp(&low) != std::cmp::Ordering::Less
                && value.cmp(&high) != std::cmp::Ordering::Greater
        })
}

/// Add what each level made to `target`.
fn add_level_outputs(
    target: &mut BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>,
    made: &BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>,
) {
    for (&level, goods) in made {
        let target = target.entry(level).or_default();
        for (id, amount) in goods {
            let prior = target.remove(id).unwrap_or_default();
            target.insert(id.clone(), prior.add(amount));
        }
    }
}

/// Finish a pass of the recipes: containers, factors, rounding and routing. `cuts` is what the levels cut from carcasses or
/// salt, apart from their other `nominal` output: a want of tools has slowed that work itself, so it takes nothing from it (CK-783).
#[expect(
    clippy::too_many_arguments,
    reason = "Finishing a recipe uses its frozen inputs, factors, locks and ledger."
)]
#[expect(
    clippy::too_many_lines,
    reason = "Container allocation, milk carries and recipe output share one boundary."
)]
pub(super) fn finish_recipe_output(
    rules: &Rules,
    place: &mut crate::PlaceState,
    index: usize,
    prices: &[u64],
    daily_factors_pm: &[u16],
    exact_tools: Option<&[crate::switching::Fraction]>,
    rates: &[Option<crate::switching::Fraction>],
    estate: &[daily_production::HoldSplit],
    reserved_stock: &[u64],
    reserved_pantry: &[u64],
    nominal: &BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>,
    cuts: &BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>,
    milk_nominal: &[BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>],
    inputs: &[u64],
    theirs: &crate::workers_part::Theirs,
    date: ck_sim::Date,
    mut ledger: crate::PlaceProductionLedger,
) -> Result<crate::PlaceProductionLedger, DataError> {
    let fail = || crate::missing_data("production.processing".into(), "invalid recipe output");
    let building = &mut place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .ok_or_else(fail)?;
    let mut uncut = nominal.clone();
    for levels in milk_nominal {
        add_level_outputs(&mut uncut, levels);
    }
    // Work to order has booked its goods already, whole and to the last fraction. Here they only count for what they are worth.
    let to_order = crate::to_order::levels(definition, building);
    let mut ordered = BTreeMap::<String, crate::switching::Fraction>::new();
    let kept;
    let nominal = if to_order.is_empty() {
        nominal
    } else {
        for (id, amount) in to_order
            .iter()
            .filter_map(|level| nominal.get(level))
            .flatten()
        {
            let sum = ordered.entry(id.clone()).or_default();
            *sum = sum.add(amount);
        }
        let others = nominal
            .iter()
            .filter(|(level, _)| !to_order.contains(level));
        kept = others
            .map(|(level, goods)| (*level, goods.clone()))
            .collect();
        &kept
    };
    let mut container_outputs = uncut.clone();
    add_level_outputs(&mut container_outputs, cuts);
    let container = crate::daily_recipe::round_container_needs(
        rules,
        definition,
        &building.level_records,
        &mut building.recipe_state,
        &container_outputs,
    )
    .ok_or_else(fail)?;
    let mut needs = Vec::new();
    for (level, milli) in container {
        let position = building
            .level_records
            .iter()
            .position(|record| record.number == level)
            .ok_or_else(fail)?;
        needs.push(upkeep::DailyNeed {
            level: position,
            class: "container".into(),
            milli,
            own_supply_micro: 0,
        });
    }
    let (allocations, containers) = upkeep::allocate_building_daily(
        rules,
        prices,
        building,
        reserved_stock,
        reserved_pantry,
        estate,
        &needs,
    )?;
    let mut factors = building
        .level_records
        .iter()
        .enumerate()
        .map(|(i, record)| (record.number, daily_factors_pm[i]))
        .collect::<BTreeMap<_, _>>();
    for (need, allocation) in needs.iter().zip(&allocations) {
        let level = building.level_records[need.level].number;
        let factor = factors.get_mut(&level).ok_or_else(fail)?;
        *factor = (*factor).min(allocation.factor_pm);
    }
    let exact_factors = if let Some(tools) = exact_tools {
        if tools.len() != building.level_records.len() {
            return Err(fail());
        }
        let mut exact = BTreeMap::new();
        for (i, record) in building.level_records.iter().enumerate() {
            let tool = &tools[i];
            if tool.cmp(&crate::switching::Fraction::ratio(1, 2)) == std::cmp::Ordering::Less
                || tool.cmp(&crate::switching::Fraction::integer(1)) == std::cmp::Ordering::Greater
            {
                return Err(fail());
            }
            let other = *factors.get(&record.number).ok_or_else(fail)?;
            exact.insert(
                record.number,
                tool.mul(&crate::switching::Fraction::ratio(u128::from(other), 1000)),
            );
        }
        Some(exact)
    } else {
        None
    };
    let mut milli = if let Some(exact) = &exact_factors {
        crate::daily_recipe::record_full_condition_value_exact(
            rules, prices, building, &uncut, exact,
        )
        .ok_or_else(fail)?;
        crate::daily_recipe::round_level_outputs_exact(
            rules,
            &mut building.recipe_state,
            nominal,
            exact,
            building.condition.value,
        )
        .ok_or_else(fail)?
    } else {
        crate::daily_recipe::record_full_condition_value(rules, prices, building, &uncut, &factors)
            .ok_or_else(fail)?;
        crate::daily_recipe::round_level_outputs(
            rules,
            &mut building.recipe_state,
            nominal,
            &factors,
            building.condition.value,
        )
        .ok_or_else(fail)?
    };
    if !cuts.is_empty() {
        crate::daily_recipe::record_full_condition_value(rules, prices, building, cuts, &factors)
            .ok_or_else(fail)?;
        let cut = crate::daily_recipe::round_level_outputs(
            rules,
            &mut building.recipe_state,
            cuts,
            &factors,
            building.condition.value,
        )
        .ok_or_else(fail)?;
        for (total, cut) in milli.iter_mut().zip(cut) {
            *total = total.checked_add(cut).ok_or_else(fail)?;
        }
    }
    let mut growth = crate::workers_part::growth(rules, definition, &milli, theirs)?;
    crate::workers_part::grow_with(rules, definition, &ordered, theirs, &mut growth)?;
    let mut output = vec![0_u64; rules.goods.len()];
    for (good, units) in std::mem::take(&mut building.recipe_state.to_order.finished) {
        *output.get_mut(good as usize).ok_or_else(fail)? = units;
    }
    for (good, amount) in milli.into_iter().enumerate() {
        if amount != 0 {
            crate::recipe::credit_output(
                rules,
                building,
                &mut output,
                &rules.goods[good].id,
                amount,
            )?;
        }
        ledger.recipe_inputs_opened[good] = inputs[good]
            .checked_add(containers[good])
            .ok_or_else(fail)?;
    }
    crate::workshop_earnings::materials(rules, building, &ledger.recipe_inputs_opened, prices)?;
    let mut milk_output = vec![0_u64; rules.goods.len()];
    for (method, levels) in milk_nominal.iter().enumerate() {
        let mut totals = BTreeMap::<usize, crate::switching::Fraction>::new();
        for (level, goods) in levels {
            let factor = if let Some(exact) = &exact_factors {
                exact.get(level).ok_or_else(fail)?.clone()
            } else {
                crate::switching::Fraction::ratio(
                    u128::from(*factors.get(level).ok_or_else(fail)?),
                    1000,
                )
            };
            for (id, amount) in goods {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(fail)?;
                let adjusted = amount.mul(&factor).mul(&crate::switching::Fraction::ratio(
                    u128::from(building.condition.value.min(60_000)),
                    60_000,
                ));
                let prior = totals
                    .remove(&good)
                    .unwrap_or_else(|| crate::switching::Fraction::integer(0));
                totals.insert(good, prior.add(&adjusted));
            }
        }
        for (good, milli) in totals {
            let carry = building
                .production_carries
                .get_mut(method)
                .and_then(|row| row.get_mut(good))
                .ok_or_else(fail)?;
            let (whole, remaining) = daily_production::accrue_fraction(
                *carry,
                &milli.div(&crate::switching::Fraction::integer(1000)),
            )
            .ok_or_else(fail)?;
            *carry = remaining;
            milk_output[good] = milk_output[good].checked_add(whole).ok_or_else(fail)?;
        }
    }
    for good in 0..rules.goods.len() {
        let amount = output[good]
            .checked_add(milk_output[good])
            .ok_or_else(fail)?;
        ledger.produced[good] = amount;
        crate::add_counter_units(
            &mut place.counters.current.produced,
            rules.goods.len(),
            good,
            amount,
            "counters.produced",
        )?;
        if amount > 0 {
            crate::add_counter_units(
                &mut place.buildings[index].current_made,
                rules.goods.len(),
                good,
                amount,
                "building.current_made",
            )?;
        }
    }
    let milk_growth =
        crate::workers_part::raw_growth(rules, &place.buildings[index], &milk_output)?;
    let day = crate::workers_part::PartDay {
        rules,
        prices,
        date,
        estate,
    };
    day.receive(place, index, &output, &growth, |place, output| {
        crate::route_daily_recipe(rules, place, index, output, rates, date, &mut ledger)
    })?;
    day.receive(place, index, &milk_output, &milk_growth, |place, output| {
        crate::route_daily_raw(rules, place, index, output, date, &mut ledger)
    })?;
    ledger.stock_after = crate::total_stored_goods(rules, place)?;
    ledger.herds_after = crate::total_herds(place, rules.herd_species.len())?;
    ledger
        .production_stock_after
        .clone_from(&ledger.stock_after);
    Ok(ledger)
}
