//! Pantry draws, eating, month projections, held reserves, and targets.

use super::{ExactRatio, FoodEnergyRules, ceil_div, nearest};

/// Draw up to the kcal target into a pop in account, owner-stock, then
/// communal-allowance order. The complete transaction is atomic.
pub fn draw_kcal(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    target: u128,
) -> Option<()> {
    let mut next = place.clone();
    let mut remaining_allowances = allowances.to_vec();
    let prices = next.prices_milli.clone();
    draw_kcal_in_place(
        rules,
        &mut next,
        pop,
        owners,
        &mut remaining_allowances,
        target,
        &prices,
        &crate::contracts::PlaceEstateLocks::default(),
    )?;
    *place = next;
    allowances.clone_from_slice(&remaining_allowances);
    Some(())
}

/// A draw outside the households' pass at supper. Caller owns a private snapshot and discards it on failure.
#[expect(
    clippy::too_many_arguments,
    reason = "The atomic food draw shares owner, allowance, price and estate snapshots."
)]
pub(crate) fn draw_kcal_in_place(
    rules: &crate::Rules,
    next: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    remaining_allowances: &mut [Vec<u64>],
    target: u128,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Option<()> {
    draw_kcal_in_turn(
        rules,
        next,
        pop,
        owners,
        remaining_allowances,
        target,
        prices,
        locks,
        &mut crate::OwnerTurn::outside(),
    )
}

/// Per-place cache shared across pops during a staged meal pass.
/// Invalidated whenever any building stock, herd, or lock state mutates.
#[derive(Default)]
pub(crate) struct MealPlaceCache {
    pub(super) protected_day: Option<Vec<Vec<u64>>>,
    pub(super) food_shares: Option<crate::PlaceFoodShares>,
    pub(super) locked_supply: Option<crate::PlaceState>,
    #[cfg(test)]
    pub(crate) locked_supply_builds: usize,
    #[cfg(test)]
    pub(crate) protected_day_builds: usize,
    #[cfg(test)]
    pub(crate) food_shares_builds: usize,
}

impl MealPlaceCache {
    pub(crate) fn is_populated(&self) -> bool {
        self.protected_day.is_some() || self.food_shares.is_some() || self.locked_supply.is_some()
    }

    pub(crate) fn invalidate(&mut self) {
        self.protected_day = None;
        self.food_shares = None;
        self.locked_supply = None;
    }

    pub(super) fn protected_day<'a>(
        &'a mut self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        prices: &[u64],
    ) -> Option<&'a [Vec<u64>]> {
        if self.protected_day.is_none() {
            let (_, protected) = crate::building_supply_protection(rules, place, prices).ok()?;
            self.protected_day = Some(protected);
            #[cfg(test)]
            {
                self.protected_day_builds += 1;
            }
        }
        self.protected_day.as_deref()
    }

    pub(super) fn ensure_locked_supply<'a>(
        &'a mut self,
        rules: &crate::Rules,
        next: &crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
        pop: usize,
    ) -> Option<&'a crate::PlaceState> {
        if let Some(view) = self.locked_supply.as_mut() {
            // Re-validate every pop's personal holds so an earlier household's stock debit
            // (e.g. `use_household_salt` opening estate-held salt) fails at the same boundary
            // as an uncached `locks.supply_view(next, rules)`.
            for (p, src_pop) in next.pops.iter().enumerate() {
                for (good, &amount) in src_pop.stock.iter().enumerate() {
                    locks.personal_available(p, good, amount)?;
                }
            }
            let src = next.pops.get(pop)?;
            let dst = view.pops.get_mut(pop)?;
            *dst = src.clone();
            for (good, stock) in dst.stock.iter_mut().enumerate() {
                *stock = locks.personal_available(pop, good, *stock)?;
            }
        } else {
            self.locked_supply = Some(locks.supply_view(next, rules)?);
            #[cfg(test)]
            {
                self.locked_supply_builds += 1;
            }
        }
        self.locked_supply.as_ref()
    }

    pub(super) fn locked_protected_day<'a>(
        &'a mut self,
        rules: &crate::Rules,
        next: &crate::PlaceState,
        prices: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        pop: usize,
    ) -> Option<(&'a crate::PlaceState, &'a [Vec<u64>])> {
        self.ensure_locked_supply(rules, next, locks, pop)?;
        if self.protected_day.is_none() {
            let supply = self.locked_supply.as_ref()?;
            let (_, protected) = crate::building_supply_protection(rules, supply, prices).ok()?;
            self.protected_day = Some(protected);
            #[cfg(test)]
            {
                self.protected_day_builds += 1;
            }
        }
        Some((self.locked_supply.as_ref()?, self.protected_day.as_deref()?))
    }

    pub(super) fn meal_diet_for(
        &mut self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop: usize,
        prices: &[u64],
        culture: Option<&[crate::culture_goods::CultureGood]>,
    ) -> Option<MealDiet> {
        #[cfg(test)]
        let had_shares = self.food_shares.is_some();
        let diet =
            meal_diet_with_shares(rules, place, pop, prices, culture, &mut self.food_shares)?;
        #[cfg(test)]
        if !had_shares && self.food_shares.is_some() {
            self.food_shares_builds += 1;
        }
        Some(diet)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Computes a household diet on the cached locked supply view."
    )]
    pub(super) fn locked_meal_diet(
        &mut self,
        rules: &crate::Rules,
        next: &crate::PlaceState,
        pop: usize,
        prices: &[u64],
        culture: Option<&[crate::culture_goods::CultureGood]>,
        locks: &crate::contracts::PlaceEstateLocks,
        sync_pop: bool,
    ) -> Option<MealDiet> {
        if self.locked_supply.is_none() || sync_pop {
            self.ensure_locked_supply(rules, next, locks, pop)?;
        }
        let supply = self.locked_supply.as_ref()?;
        #[cfg(test)]
        let had_shares = self.food_shares.is_some();
        let diet =
            meal_diet_with_shares(rules, supply, pop, prices, culture, &mut self.food_shares)?;
        #[cfg(test)]
        if !had_shares && self.food_shares.is_some() {
            self.food_shares_builds += 1;
        }
        Some(diet)
    }
}

// Caller owns a private snapshot and discards it on failure.
#[expect(
    clippy::too_many_arguments,
    reason = "The atomic food draw shares owner, allowance, price and estate snapshots."
)]
pub(super) fn draw_kcal_in_turn(
    rules: &crate::Rules,
    next: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    remaining_allowances: &mut [Vec<u64>],
    target: u128,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
) -> Option<()> {
    draw_kcal_in_turn_cached(
        rules,
        next,
        pop,
        owners,
        remaining_allowances,
        target,
        prices,
        locks,
        turn,
        None,
        None,
    )
    .map(|_| ())
}

// Caller owns a private snapshot and discards it on failure.
// Returns `Some(true)` if any storehouse or building stock was drawn from.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The atomic food draw shares owner, allowance, price and estate snapshots."
)]
pub(super) fn draw_kcal_in_turn_cached(
    rules: &crate::Rules,
    next: &mut crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    remaining_allowances: &mut [Vec<u64>],
    target: u128,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
    precomputed_supply: Option<&crate::PlaceState>,
    mut cache: Option<&mut MealPlaceCache>,
) -> Option<bool> {
    if owners.len() != next.buildings.len()
        || remaining_allowances.len() != next.pops.len()
        || pop >= next.pops.len()
    {
        return None;
    }
    let local = &next.pops[pop];
    if local.stock.len() != rules.goods.len()
        || (!local.consumption.pantry_kcal.is_empty()
            && local.consumption.pantry_kcal.len() != rules.goods.len())
    {
        return None;
    }
    let mut held = rules
        .goods
        .iter()
        .enumerate()
        .try_fold(0_u128, |sum, (i, good)| {
            sum.checked_add(
                u128::from(locks.personal_available(pop, i, local.stock[i])?)
                    * u128::from(good.kcal),
            )?
            .checked_add(u128::from(
                local.consumption.pantry_kcal.get(i).copied().unwrap_or(0),
            ))
        })?;
    if held >= target {
        return Some(false);
    }
    let owned_protected;
    let protected: &[Vec<u64>] = if locks.is_empty() {
        if let Some(cache) = cache.as_deref_mut() {
            cache.protected_day(rules, next, prices)?
        } else {
            let (_, p) = crate::building_supply_protection(rules, next, prices).ok()?;
            owned_protected = p;
            &owned_protected
        }
    } else if let Some(cache) = cache.as_deref_mut() {
        cache
            .locked_protected_day(rules, next, prices, locks, pop)?
            .1
    } else if let Some(supply) = precomputed_supply {
        let (_, p) = crate::building_supply_protection(rules, supply, prices).ok()?;
        owned_protected = p;
        &owned_protected
    } else {
        let supply = locks.supply_view(next, rules)?;
        let (_, p) = crate::building_supply_protection(rules, &supply, prices).ok()?;
        owned_protected = p;
        &owned_protected
    };
    let mut building_mutated = false;
    let storehouse = next
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_some());
    let mut draw = |place: &mut crate::PlaceState, good: usize, available: u64| -> Option<u64> {
        let kcal = u128::from(rules.goods[good].kcal);
        if kcal == 0 || held >= target {
            return Some(0);
        }
        let units = u64::try_from((target - held).div_ceil(kcal))
            .unwrap_or(u64::MAX)
            .min(available);
        let left = crate::receive_pop(rules, &mut place.pops[pop], good, units).ok()?;
        let moved = units.checked_sub(left)?;
        held = held.checked_add(u128::from(moved) * kcal)?;
        Some(moved)
    };
    if let Some(index) = storehouse {
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index]
                .storehouse_accounts
                .as_ref()?
                .pops
                .get(pop)?
                .get(good)?;
            let available = locks.account_available(index, pop, good, physical)?;
            let moved = draw(next, good, available)?;
            if moved != 0 {
                building_mutated = true;
                let key = u32::try_from(good).ok()?;
                let owner = u32::try_from(pop).ok()?;
                let before = next.pops[pop].stock[good].checked_sub(moved)?;
                let mut age = next.buildings[index]
                    .recipe_state
                    .account_spoilage
                    .get(&owner)
                    .cloned()
                    .unwrap_or_default();
                age.transfer(
                    &mut next.pops[pop].consumption.stock_spoilage,
                    key,
                    physical,
                    moved,
                    before,
                    1,
                )?;
                if age.is_empty() {
                    next.buildings[index]
                        .recipe_state
                        .account_spoilage
                        .remove(&owner);
                } else {
                    next.buildings[index]
                        .recipe_state
                        .account_spoilage
                        .insert(owner, age);
                }
            }
            crate::debit_storehouse(&mut next.buildings[index], Some(pop), good, moved).ok()?;
        }
    }
    for index in crate::needs_draw_order(&next.buildings) {
        if next.buildings[index].storehouse_accounts.is_some() || *owners.get(index)?.get(pop)? == 0
        {
            continue;
        }
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index].stock.get(good)?;
            let available = locks
                .building_available(
                    index,
                    crate::contracts::Resource::Good(u32::try_from(good).ok()?),
                    physical,
                )?
                .saturating_sub(*protected.get(index)?.get(good)?);
            let pool = crate::TurnPool::Free(good);
            let available = turn.most(owners.get(index)?, index, pool, available);
            let moved = draw(next, good, available)?;
            turn.took(index, pool, moved);
            if moved != 0 {
                building_mutated = true;
                let key = u32::try_from(good).ok()?;
                let before = next.pops[pop].stock[good].checked_sub(moved)?;
                let mut age = next.buildings[index].recipe_state.stock_spoilage.clone();
                age.transfer(
                    &mut next.pops[pop].consumption.stock_spoilage,
                    key,
                    physical,
                    moved,
                    before,
                    1,
                )?;
                next.buildings[index].recipe_state.stock_spoilage = age;
            }
            let locked = locks.building_good_split(index, u32::try_from(good).ok()?)?;
            crate::daily_production::debit_building(
                &mut next.buildings[index],
                good,
                moved,
                locked,
                crate::daily_production::DrawSource::Ordinary,
            )?;
            crate::workshop_earnings::taken_home(
                rules,
                &mut next.buildings[index],
                good,
                moved,
                *prices.get(good)?,
            )
            .ok()?;
        }
    }
    if let Some(index) = storehouse
        && *owners.get(index)?.get(pop)? > 0
    {
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index]
                .storehouse_accounts
                .as_ref()?
                .communal
                .get(good)?;
            let available = locks
                .building_available(
                    index,
                    crate::contracts::Resource::Good(u32::try_from(good).ok()?),
                    physical,
                )?
                .saturating_sub(*protected.get(index)?.get(good)?)
                .min(*remaining_allowances.get(pop)?.get(good)?);
            let moved = draw(next, good, available)?;
            if moved != 0 {
                building_mutated = true;
                let key = u32::try_from(good).ok()?;
                let before = next.pops[pop].stock[good].checked_sub(moved)?;
                let mut age = next.buildings[index].recipe_state.communal_spoilage.clone();
                age.transfer(
                    &mut next.pops[pop].consumption.stock_spoilage,
                    key,
                    physical,
                    moved,
                    before,
                    1,
                )?;
                next.buildings[index].recipe_state.communal_spoilage = age;
            }
            let locked = locks.building_good_split(index, u32::try_from(good).ok()?)?;
            crate::daily_production::debit_building(
                &mut next.buildings[index],
                good,
                moved,
                locked,
                crate::daily_production::DrawSource::Ordinary,
            )?;
            remaining_allowances[pop][good] = remaining_allowances[pop][good].checked_sub(moved)?;
        }
    }
    if building_mutated && let Some(cache) = cache {
        cache.invalidate();
    }
    Some(building_mutated)
}

/// Whole kcal currently drawable from the pop's own store and pantry.
#[must_use]
pub fn drawable_kcal(rules: &crate::Rules, pop: &crate::PopState) -> Option<u128> {
    if pop.stock.len() != rules.goods.len()
        || (!pop.consumption.pantry_kcal.is_empty()
            && pop.consumption.pantry_kcal.len() != rules.goods.len())
    {
        return None;
    }
    rules
        .goods
        .iter()
        .enumerate()
        .try_fold(0_u128, |sum, (i, good)| {
            let pantry = pop.consumption.pantry_kcal.get(i).copied().unwrap_or(0);
            if good.kcal == 0 && pantry != 0 {
                return None;
            }
            sum.checked_add(u128::from(pop.stock[i]).checked_mul(u128::from(good.kcal))?)?
                .checked_add(u128::from(pantry))
        })
}

/// Draw the realised meal from the pop's own stock and opened pantries.
/// Returns per-good kcal eaten. It changes nothing on invalid inputs or overflow.
pub fn eat_kcal(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    requested: u64,
) -> Option<Vec<u128>> {
    let mut next = pop.clone();
    let eaten = eat_kcal_in_place(rules, &mut next, requested)?;
    *pop = next;
    Some(eaten)
}

pub(crate) struct MealDiet {
    prepared: crate::diet_classes::PreparedDiet,
    knowledge: Vec<crate::diet_classes::Knowledge>,
    trial_pm: u16,
    wealth_pm: u16,
}

pub(crate) fn meal_diet(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
) -> Option<MealDiet> {
    let mut shares_slot = None;
    meal_diet_with_shares(rules, place, pop_index, prices, culture, &mut shares_slot)
}

pub(super) fn meal_diet_with_shares(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    shares_slot: &mut Option<crate::PlaceFoodShares>,
) -> Option<MealDiet> {
    let pop = place.pops.get(pop_index)?;
    let profile = rules.diet_profiles.get(&pop.kind)?;
    if culture.is_some_and(|items| items.len() != rules.goods.len()) {
        return None;
    }
    let knowledge = (0..rules.goods.len())
        .map(|index| {
            let item = culture.and_then(|items| items.get(index));
            crate::diet_classes::Knowledge {
                known: item.is_none_or(|good| good.known),
                factor_pm: item.map_or(1000, |good| good.factor_pm),
                present: u32::try_from(index)
                    .ok()
                    .and_then(|key| place.market.0.get(&key))
                    .is_some_and(|entry| entry.present_today),
            }
        })
        .collect::<Vec<_>>();
    let wealth_pm = 500_u16.checked_add(pop.consumption.luxuries_pm / 2)?;
    let trial_pm = rules.goods_foundation.trial_pm;
    let (target, _, _) =
        crate::food_target_components_with_shares(rules, place, pop_index, shares_slot).ok()?;
    let prepared = crate::diet_classes::prepare_diet(
        rules, profile, &knowledge, prices, target, trial_pm, wealth_pm,
    )?;
    Some(MealDiet {
        prepared,
        knowledge,
        trial_pm,
        wealth_pm,
    })
}

// Caller owns a private snapshot and discards it on failure.
fn eat_kcal_in_place(
    rules: &crate::Rules,
    next: &mut crate::PopState,
    requested: u64,
) -> Option<Vec<u128>> {
    eat_kcal_with_diet(rules, next, requested, None)
}

/// Eat only unlocked personal stock while keeping the locked share's spoilage age.
pub(crate) fn eat_kcal_with_locks(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    pop_index: usize,
    locks: &crate::contracts::PlaceEstateLocks,
    requested: u64,
    diet: Option<&MealDiet>,
) -> Option<Vec<u128>> {
    let mut available = pop.clone();
    let mut reserved = Vec::with_capacity(available.stock.len());
    let mut free_before = Vec::with_capacity(available.stock.len());
    for (good, stock) in available.stock.iter_mut().enumerate() {
        let free = locks.personal_available(pop_index, good, *stock)?;
        reserved.push(*stock - free);
        free_before.push(free);
        *stock = free;
    }
    available.consumption.stock_spoilage = crate::spoilage::Ages::default();
    let eaten = eat_kcal_with_diet(rules, &mut available, requested, diet)?;
    let mut stock_age = pop.consumption.stock_spoilage.clone();
    let mut pantry_age = pop.consumption.pantry_spoilage.clone();
    for (good, (stock, held)) in available.stock.iter_mut().zip(reserved).enumerate() {
        let opened = free_before[good].checked_sub(*stock)?;
        let pantry_before = pop.consumption.pantry_kcal.get(good).copied().unwrap_or(0);
        let key = u32::try_from(good).ok()?;
        if opened > 0 {
            stock_age.transfer(
                &mut pantry_age,
                key,
                pop.stock[good],
                opened,
                pantry_before,
                rules.goods[good].kcal,
            )?;
        }
        if eaten[good] > 0 {
            let holding = pantry_before.checked_add(opened.checked_mul(rules.goods[good].kcal)?)?;
            let age = pantry_age.get(key);
            let removed =
                crate::spoilage::moved_remainder(holding, age, u64::try_from(eaten[good]).ok()?)?;
            pantry_age.set(key, age.checked_sub(removed)?);
        }
        *stock = stock.checked_add(held)?;
    }
    available.consumption.stock_spoilage = stock_age;
    available.consumption.pantry_spoilage = pantry_age;
    *pop = available;
    Some(eaten)
}

#[expect(
    clippy::too_many_lines,
    reason = "Diet assignment and the aged meal are settled together. "
)]
pub(crate) fn eat_kcal_with_diet(
    rules: &crate::Rules,
    next: &mut crate::PopState,
    requested: u64,
    diet: Option<&MealDiet>,
) -> Option<Vec<u128>> {
    if next.stock.len() != rules.goods.len() {
        return None;
    }
    if next.consumption.pantry_kcal.is_empty() {
        next.consumption.pantry_kcal = vec![0; rules.goods.len()];
    }
    if next.consumption.pantry_kcal.len() != rules.goods.len()
        || !next.consumption.stock_spoilage.valid_for(&next.stock)
        || !next
            .consumption
            .pantry_spoilage
            .valid_for(&next.consumption.pantry_kcal)
    {
        return None;
    }
    let mut held = Vec::with_capacity(rules.goods.len());
    for (i, good) in rules.goods.iter().enumerate() {
        let pantry = next.consumption.pantry_kcal[i];
        if good.kcal == 0 && pantry != 0 {
            return None;
        }
        held.push(
            u128::from(next.stock[i])
                .checked_mul(u128::from(good.kcal))?
                .checked_add(u128::from(pantry))?,
        );
    }
    let available = held.iter().try_fold(0_u128, |sum, &n| sum.checked_add(n))?;
    let intake = u128::from(requested).min(available);
    let eaten = if let Some(diet) = diet {
        let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
        let units = next
            .stock
            .iter()
            .map(|&amount| u128::from(amount))
            .collect::<Vec<_>>();
        let pantry = next
            .consumption
            .pantry_kcal
            .iter()
            .map(|&value| u128::from(value))
            .collect::<Vec<_>>();
        let limits = vec![u128::MAX; rules.goods.len()];
        let assignment = crate::diet_classes::assign_held_with_other(
            &kcal,
            &units,
            &pantry,
            &limits,
            &diet.prepared.entries,
        )?;
        let rows =
            crate::diet_classes::meal_rows(&assignment, &kcal, &next.consumption.pantry_kcal)?;
        let mut unassigned = held.clone();
        for row in &rows {
            for (remaining, amount) in unassigned.iter_mut().zip(row) {
                *remaining = remaining.checked_sub(*amount)?;
            }
        }
        let targets = crate::diet_classes::group_targets(
            intake,
            &diet.prepared.weights,
            &diet.knowledge,
            diet.trial_pm,
            diet.wealth_pm,
        )?;
        let members = diet
            .prepared
            .entries
            .iter()
            .map(|entry| entry.members.clone())
            .collect::<Vec<_>>();
        crate::diet_classes::meal_distribution(
            intake,
            &targets.entries,
            &rows,
            &members,
            &unassigned,
        )?
    } else {
        crate::apportion_food(intake, &held).ok()?
    };
    for (i, (&amount, good)) in eaten.iter().zip(&rules.goods).enumerate() {
        if amount == 0 {
            continue;
        }
        let pantry = u128::from(next.consumption.pantry_kcal[i]);
        let missing = amount.saturating_sub(pantry);
        let units = missing.div_ceil(u128::from(good.kcal));
        let units = u64::try_from(units).ok()?;
        let key = u32::try_from(i).ok()?;
        next.consumption.stock_spoilage.transfer(
            &mut next.consumption.pantry_spoilage,
            key,
            next.stock[i],
            units,
            next.consumption.pantry_kcal[i],
            good.kcal,
        )?;
        next.stock[i] = next.stock[i].checked_sub(units)?;
        let opened = next.consumption.pantry_kcal[i].checked_add(units.checked_mul(good.kcal)?)?;
        let age = next.consumption.pantry_spoilage.get(key);
        let eaten_age = crate::spoilage::moved_remainder(opened, age, u64::try_from(amount).ok()?)?;
        next.consumption
            .pantry_spoilage
            .set(key, age.checked_sub(eaten_age)?);
        let remaining = pantry
            .checked_add(u128::from(units).checked_mul(u128::from(good.kcal))?)?
            .checked_sub(amount)?;
        next.consumption.pantry_kcal[i] = u64::try_from(remaining).ok()?;
    }
    Some(eaten)
}

/// Food in a pop's returning trade cargo, excluding supplies and outbound wants, in whole kcal.
#[must_use]
pub fn inbound_kcal(rules: &crate::Rules, place: &crate::PlaceState, pop: usize) -> Option<u128> {
    let mut total = 0_u128;
    for trip in &place.trade.expeditions {
        if trip.trader as usize != pop || (!trip.traded && trip.phase != crate::Phase::Homeward) {
            continue;
        }
        if trip.cargo.len() != rules.goods.len() {
            return None;
        }
        for (good, &units) in rules.goods.iter().zip(&trip.cargo) {
            total = total.checked_add(u128::from(units).checked_mul(u128::from(good.kcal))?)?;
        }
    }
    Some(total)
}

/// Per-place precomputed ownership shares and supply protection, reused across all pops in a place
/// to avoid redundant O(pops * buildings) recomputation when building read-only food views.
#[derive(Clone, Debug)]
pub struct PlaceFoodContext {
    owners: Vec<Vec<u64>>,
    protected: Vec<Vec<u64>>,
}

impl PlaceFoodContext {
    /// Precomputes building owner shares and protected supplies once for `place`.
    #[must_use]
    pub fn new(rules: &crate::Rules, place: &crate::PlaceState) -> Option<Self> {
        let mut memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        crate::ownership_shares::owner_shares_readonly_all_into(
            place,
            crate::ownership_shares::OwnershipRead::Contract,
            &mut memo,
        )
        .ok()?;
        let owners = memo.into_shares();
        let (_, protected) =
            crate::building_supply_protection(rules, place, &place.prices_milli).ok()?;
        Some(Self { owners, protected })
    }

    /// Food held by `pop` using the precomputed ownership shares and supply protection.
    #[must_use]
    pub fn held_kcal(
        &self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Option<u128> {
        held_kcal_with_protected(rules, place, pop, &self.owners, &self.protected)
    }

    /// Twelve-month food-for-the-year projection reusing precomputed `(burn, daily_eaten)` and `held`.
    #[must_use]
    pub fn year_projection_from(
        &self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop_index: usize,
        today: ck_sim::Date,
        daily_flow: (u64, u64),
        held: u128,
    ) -> Option<Vec<(u16, u8, i64)>> {
        let (burn, daily_eaten) = daily_flow;
        if burn == 0 {
            return None;
        }
        year_projection_inner(rules, place, pop_index, today, burn, daily_eaten, held)
    }
}

/// Project food-for-the-year at the start of each coming month, as the sustainability score in whole millionths.
/// Uses the previous year's monthly receipts, today's intake and known cargo arrivals.
#[must_use]
pub fn year_projection(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    today: ck_sim::Date,
) -> Option<Vec<(u16, u8, i64)>> {
    let pop = place.pops.get(pop_index)?;
    let recorded_burn = pop.consumption.last_food_burn;
    let (burn, daily_eaten) = if recorded_burn > 0 {
        (recorded_burn, pop.consumption.last_food_eaten)
    } else {
        let live_burn = super::household_burn(rules, place, pop_index)?.total;
        if live_burn == 0 {
            return None;
        }
        (live_burn, live_burn)
    };
    let context = PlaceFoodContext::new(rules, place)?;
    let held = context.held_kcal(rules, place, pop_index)?;
    year_projection_inner(rules, place, pop_index, today, burn, daily_eaten, held)
}

fn year_projection_inner(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    today: ck_sim::Date,
    burn: u64,
    daily_eaten: u64,
    held_u128: u128,
) -> Option<Vec<(u16, u8, i64)>> {
    let pop = place.pops.get(pop_index)?;
    let mut held = i128::try_from(held_u128).ok()?;
    let mut cargo = [0_i128; 12];
    let now = ck_sim::GameTime::from_date(today).ok()?.hours();
    for trip in &place.trade.expeditions {
        if trip.trader as usize != pop_index
            || (!trip.traded && trip.phase != crate::Phase::Homeward)
        {
            continue;
        }
        if trip.cargo.len() != rules.goods.len() {
            return None;
        }
        let amount =
            trip.cargo
                .iter()
                .zip(&rules.goods)
                .try_fold(0_i128, |sum, (&units, good)| {
                    sum.checked_add(i128::from(units).checked_mul(i128::from(good.kcal))?)
                })?;
        let arrival = trip
            .remaining_hours(rules)
            .and_then(|hours| u64::try_from(hours.ceil().to_integer()).ok())
            .and_then(|hours| now.checked_add(hours))
            .and_then(|hours| ck_sim::GameTime::from_hours(hours).date().ok());
        let offset = arrival.map_or(0, |date| {
            (i32::from(date.year) - i32::from(today.year)) * 12 + i32::from(date.month)
                - i32::from(today.month)
        });
        if let Ok(offset) = usize::try_from(offset)
            && offset < cargo.len()
        {
            cargo[offset] += amount;
        }
    }
    let mut cargo_remaining = i128::try_from(inbound_kcal(rules, place, pop_index)?).ok()?;
    let annual_receipts = pop
        .consumption
        .food_history
        .net_expected_kcal(&pop.consumption.food_out_history);
    let receipt_months = pop.consumption.food_history.forecast_months();
    let paid_months = pop.consumption.food_out_history.forecast_months();
    let mut year = today.year;
    let mut month = today.month;
    let mut out = Vec::with_capacity(12);
    for offset in 0..12 {
        let month_days = ck_sim::days_in_month(year, month).ok()?;
        let days = if offset == 0 {
            month_days.checked_sub(today.day)?.checked_add(1)?
        } else {
            month_days
        };
        // The month's receipts over the days left in it, rounded once to a whole kcal.
        let receipt = nearest(
            (i128::from(receipt_months[offset]) - i128::from(paid_months[offset]))
                .checked_mul(i128::from(days))?,
            i128::from(month_days),
        )?;
        held = held
            .checked_add(receipt)?
            .checked_add(cargo[offset])?
            .checked_sub(i128::from(daily_eaten).checked_mul(i128::from(days))?)?
            .max(0);
        cargo_remaining = (cargo_remaining - cargo[offset]).max(0);
        if month == 12 {
            year = year.checked_add(1)?;
            month = 1;
        } else {
            month += 1;
        }
        let covered = held
            .checked_add(annual_receipts)?
            .checked_add(cargo_remaining)?
            .max(0);
        let score = nearest(
            covered.checked_mul(1_000_000)?,
            i128::from(burn).checked_mul(i128::from(rules.food_energy.forecast_days))?,
        )?;
        out.push((year, month, i64::try_from(score).ok()?));
    }
    Some(out)
}

/// Food held by a pop: its stock and pantry, its storehouse claim, and its
/// share of non-storehouse producing stock, in whole kcal. A physical storehouse is not counted twice.
#[must_use]
pub fn held_kcal(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
) -> Option<u128> {
    held_kcal_at_prices(rules, place, pop, owners, &place.prices_milli)
}

/// The exact sum of the parts held, rounded once (CK-538 rule 14): a share of a communal stock is in thousandths of a
/// kcal and is added before the rounding.
pub(crate) fn held_kcal_at_prices(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    prices: &[u64],
) -> Option<u128> {
    let (_, protected) = crate::building_supply_protection(rules, place, prices).ok()?;
    held_kcal_with_protected(rules, place, pop, owners, &protected)
}

pub(super) fn held_kcal_with_protected(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    protected: &[Vec<u64>],
) -> Option<u128> {
    let person = place.pops.get(pop)?;
    if person.stock.len() != rules.goods.len()
        || (!person.consumption.pantry_kcal.is_empty()
            && person.consumption.pantry_kcal.len() != rules.goods.len())
        || owners.len() != place.buildings.len()
    {
        return None;
    }
    let mut whole = 0_u128;
    // Thousandths of a kcal from the shares of communal stocks.
    let mut shared = 0_u128;
    for (index, good) in rules.goods.iter().enumerate() {
        whole = whole
            .checked_add(u128::from(person.stock[index]).checked_mul(u128::from(good.kcal))?)?;
        whole = whole.checked_add(u128::from(
            person
                .consumption
                .pantry_kcal
                .get(index)
                .copied()
                .unwrap_or(0),
        ))?;
    }
    for (building_index, (building, shares)) in place.buildings.iter().zip(owners).enumerate() {
        if shares.len() != place.pops.len() || building.stock.len() != rules.goods.len() {
            return None;
        }
        if let Some(accounts) = &building.storehouse_accounts {
            let account = accounts.pops.get(pop)?;
            if account.len() != rules.goods.len() {
                return None;
            }
            for (units, good) in account.iter().zip(&rules.goods) {
                whole =
                    whole.checked_add(u128::from(*units).checked_mul(u128::from(good.kcal))?)?;
            }
        }
        if shares[pop] > 1000 {
            return None;
        }
        let communal = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        if communal.len() != rules.goods.len() {
            return None;
        }
        for (good_index, (units, good)) in communal.iter().zip(&rules.goods).enumerate() {
            let household = units.saturating_sub(*protected.get(building_index)?.get(good_index)?);
            shared = shared.checked_add(
                u128::from(household)
                    .checked_mul(u128::from(good.kcal))?
                    .checked_mul(u128::from(shares[pop]))?,
            )?;
        }
    }
    // The shares are in thousandths: round the sum once.
    let rounded = u128::try_from(nearest(i128::try_from(shared).ok()?, 1000)?).ok()?;
    whole.checked_add(rounded)
}

/// The target is the annual gap, bounded by 60 and 365 days' burn, in whole kcal.
#[must_use]
pub fn food_target(rules: &FoodEnergyRules, burn: u64, expected: i128) -> Option<u128> {
    if !rules.valid() {
        return None;
    }
    let annual = i128::from(burn).checked_mul(i128::from(rules.forecast_days))?;
    let minimum = i128::from(burn).checked_mul(i128::from(rules.target_min_days))?;
    u128::try_from((annual - expected).clamp(minimum, annual)).ok()
}

/// Food target when everyone is away uses 60 days of their at-home burn.
#[must_use]
pub fn household_target(
    rules: &FoodEnergyRules,
    burn: u64,
    all_home: u64,
    expected: i128,
) -> Option<u128> {
    if !rules.valid() {
        return None;
    }
    if burn == 0 {
        u128::from(all_home).checked_mul(u128::from(rules.target_min_days))
    } else {
        food_target(rules, burn, expected)
    }
}

/// Cheapest reference person-month of food, in the opening price's units.
#[must_use]
pub fn minimum_food_month(goods: &[crate::Good], prices: &[u64]) -> Option<ExactRatio> {
    if goods.len() != prices.len() {
        return None;
    }
    goods
        .iter()
        .zip(prices)
        .filter(|(good, _)| good.kcal > 0)
        .map(|(good, &price)| ExactRatio::from_signed(i128::from(price), i128::from(good.kcal)))
        .min()
        .map(|unit| unit * ExactRatio::from(30 * 2400))
}

/// Convert a kcal-share food target to whole units of a food good, rounded up.
#[must_use]
pub fn target_units(target: u128, kcal_share_pm: u16, kcal_per_unit: u64) -> Option<u64> {
    if kcal_share_pm > 1000 || kcal_per_unit == 0 {
        return None;
    }
    let numerator = i128::try_from(target)
        .ok()?
        .checked_mul(i128::from(kcal_share_pm))?;
    u64::try_from(ceil_div(
        numerator,
        1000_i128.checked_mul(i128::from(kcal_per_unit))?,
    )?)
    .ok()
}
