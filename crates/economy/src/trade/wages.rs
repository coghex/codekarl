//! Hired-crew building positions, wage goods, payments, and accounting.

use crate::home_goods::HomeParts;
use crate::{DataError, PlaceState, Rules, missing_data, pop_market_holding};

/// The order in which goods are tried for a hired pop's wage. Both try the same goods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WageOrder {
    /// Any food first for a pop that is short of food, then what it lacks of its food, then what else it lacks, each by the worth of
    /// the lack, then any other food (CK-699).
    NeedsFirst,
    /// What it lacks by units, then any other food.
    UnitsFirst,
}

/// What the trader pays a hired pop and in what goods, the pop's needs first.
pub(crate) fn wage_goods_with_locks(
    rules: &Rules,
    place: &PlaceState,
    payer: usize,
    hired: usize,
    wage_milli: u128,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(usize, u64)>, DataError> {
    let order = WageOrder::NeedsFirst;
    wage_goods_in(order, rules, place, payer, hired, wage_milli, locks)
}

/// What the trader pays a hired pop and in what goods: the fewest whole units of one good worth at least the wage, from the goods the
/// hired pop lacks and every other food, in the first of which, by the order given, the trader holds enough and the hired pop's store
/// takes all of it (r5 3.4). `None` when nothing can pay it.
pub(crate) fn wage_goods_in(
    order: WageOrder,
    rules: &Rules,
    place: &PlaceState,
    payer: usize,
    hired: usize,
    wage_milli: u128,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(usize, u64)>, DataError> {
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place, rules)
                .ok_or_else(|| missing_data("trade.wage".into(), "invalid estate locks"))?,
        )
    };
    let supply = view.as_ref().unwrap_or(place);
    let food_targets = crate::live_food_targets(rules, supply, hired)?;
    let hungry = crate::food_plan::short_of_food(rules, place, supply, hired)?;
    // Each good with its rank and the size of its lack: the least rank first, then the greatest lack, then the goods' order.
    let mut candidates = Vec::new();
    let groups = crate::comfort_groups::comfort_groups(rules, &place.pops[hired], None, &[])?;
    let mut members = vec![0; rules.goods.len()];
    crate::comfort_groups::set_member_targets(&groups, place, place, hired, &mut members)?;
    for (good, item) in rules.goods.iter().enumerate() {
        let (mut lack, mut food_lack) = (0, 0);
        let animal = |species: &crate::HerdSpecies| species.animal == item.id;
        if !rules.herd_species.iter().any(animal) {
            let held = pop_market_holding(place, hired, good)?;
            let target = food_targets[good];
            lack = if crate::comfort_groups::group_of(&groups, good).is_some() {
                members[good]
            } else {
                crate::pop_target_from_food(rules, &place.pops[hired], good, target, hungry)?
            }
            .saturating_sub(held);
            food_lack = target.saturating_sub(held);
        }
        let worth = |units: u128| units.saturating_mul(u128::from(place.prices_milli[good]));
        let place_in_order = match order {
            WageOrder::NeedsFirst if hungry && item.kcal > 0 => (0, worth(lack)),
            WageOrder::NeedsFirst if food_lack > 0 => (1, worth(food_lack)),
            WageOrder::NeedsFirst if lack > 0 => (2, worth(lack)),
            WageOrder::UnitsFirst if lack > 0 => (2, lack),
            _ if item.kcal > 0 => (3, 0),
            _ => continue,
        };
        candidates.push((place_in_order, good));
    }
    candidates.sort_by_key(|&((rank, size), good)| (rank, std::cmp::Reverse(size), good));
    let kept = crate::food_plan::kept_at(rules, place, payer, locks)?;
    for (_, good) in candidates {
        let price = u128::from(place.prices_milli[good]);
        if price == 0 {
            continue;
        }
        let units = u64::try_from(wage_milli.div_ceil(price).max(1))
            .map_err(|_| missing_data("trade.wage".to_owned(), "wage units exceed u64"))?;
        let kept = u128::from(kept.of(good, true));
        if pop_market_holding(supply, payer, good)?.saturating_sub(kept) < u128::from(units) {
            continue;
        }
        let home = crate::HomeSize::of(rules, &place.pops[hired])?;
        let occupied = crate::pop_occupied_stock(rules, &place.pops[hired])?;
        let accepts = crate::pop_store_accepts(rules, home, &occupied, good, units)?;
        if accepts == units {
            return Ok(Some((good, units)));
        }
    }
    Ok(None)
}

/// Record both sides of a committed hired-crew wage in the current month.
pub(crate) fn record_hired_wage(
    rules: &Rules,
    place: &mut PlaceState,
    payer: usize,
    hired: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .and_then(|item| item.kcal.checked_mul(units))
        .ok_or_else(|| missing_data("trade.wage".into(), "wage food kcal overflow"))?;
    let mut out = place.pops[payer].consumption.food_out_history.clone();
    let mut incoming = place.pops[hired].consumption.food_history.clone();
    if !out.receive(kcal) || !incoming.receive(kcal) {
        return Err(missing_data(
            "trade.wage".into(),
            "wage food history overflow",
        ));
    }
    place.pops[payer].consumption.food_out_history = out;
    place.pops[hired].consumption.food_history = incoming;
    Ok(())
}

/// Takes `units` of a good from a pop: its store first, then its storehouse accounts in building order. Nothing leaves it where they are
/// too few.
#[cfg(test)]
pub(crate) fn pay_from(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    pay_from_with_locks(
        rules,
        place,
        pop,
        good,
        units,
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .map(|_| ())
}

pub(crate) fn pay_from_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<crate::spoilage::Ages, DataError> {
    let grain = rules.goods.get(good).is_some_and(crate::Good::is_unmilled);
    let kept = if grain {
        crate::food_plan::kept_at(rules, place, pop, locks)?
    } else {
        crate::food_plan::Kept::default()
    };
    let parts = HomeParts::of(place, Some(locks), pop, good, units, &kept)?;
    if parts.units() < units {
        return Err(missing_data(
            "trade.wage".into(),
            "the payer holds too little",
        ));
    }
    let mut moved_age = crate::spoilage::Ages::default();
    parts.take(place, pop, good, 0, &mut moved_age)?;
    crate::fuel::debit_comfort_first(rules, &mut place.pops[pop], good, parts.store);
    Ok(moved_age)
}
