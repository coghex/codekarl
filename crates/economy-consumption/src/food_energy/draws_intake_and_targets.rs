//! Pantry draws, eating, month projections, held reserves, and targets.

use std::collections::BTreeMap;

use super::{
    ExactRatio, FoodEnergyRules, ceil_div,
    fetch::Lack,
    from_stores::{self, Room},
    nearest,
    plate::{Foods, Larder, Needs, mend_gap},
};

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
        &mut crate::owner_turn::OwnerTurn::outside(),
    )
}

/// Per-place cache shared across pops during a staged meal pass.
/// Invalidated whenever any building stock, herd, or lock state mutates.
#[derive(Default)]
pub struct MealPlaceCache {
    pub(super) protected_day: Option<Vec<Vec<u64>>>,
    pub(super) locked_supply: Option<crate::PlaceState>,
    /// At supper, in place of `locked_supply`: each building as it was when it was last read, and without what is held in it, if anything.
    seen: Vec<(crate::BuildingState, Option<crate::BuildingState>)>,
    /// Whether a building may have changed since.
    stale: bool,
    /// Whether this is a supper: the homes come before the keeping recipes, so that nothing fresh is kept back for those (CK-793).
    pub(super) homes_first: bool,
    /// What each home may still take today of the unmilled grain in the buildings, for its last resort (CK-895).
    pub grain: super::last_resort::GrainRights,
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) locked_supply_builds: usize,
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) protected_day_builds: usize,
}

impl MealPlaceCache {
    pub(crate) fn at_supper() -> Self {
        Self {
            homes_first: true,
            ..Self::default()
        }
    }

    /// Whether it holds what a meal worked out, and that is still right.
    pub fn is_populated(&self) -> bool {
        !self.stale && (self.protected_day.is_some() || self.locked_supply.is_some())
    }

    /// The place has changed, so what was worked out no longer counts.
    pub fn invalidate(&mut self) {
        if self.homes_first {
            self.stale = true;
        } else {
            self.forget();
        }
    }

    /// Drops everything, as after a change of the holds.
    pub(crate) fn forget(&mut self) {
        self.protected_day = None;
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
            #[cfg(any(test, feature = "test-fixtures"))]
            {
                self.protected_day_builds += 1;
            }
        }
        self.protected_day.as_deref()
    }

    /// The same of a place with holds on it or without.
    pub(super) fn protected<'a>(
        &'a mut self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        prices: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        pop: usize,
    ) -> Option<&'a [Vec<u64>]> {
        if self.homes_first {
            self.catch_up(rules, place, prices, locks)?;
            self.protected_day.as_deref()
        } else if locks.is_empty() {
            self.protected_day(rules, place, prices)
        } else {
            Some(
                self.locked_protected_day(rules, place, prices, locks, pop)?
                    .1,
            )
        }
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
            #[cfg(any(test, feature = "test-fixtures"))]
            {
                self.locked_supply_builds += 1;
            }
        }
        self.locked_supply.as_ref()
    }

    /// Brings what is kept of the buildings at supper up to date: their stores without the holds, and what they keep back. Only those that
    /// have changed since are read again.
    fn catch_up(
        &mut self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        prices: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Option<()> {
        let Some(protected) = self.protected_day.as_mut() else {
            locks.validate_against(place, rules)?;
            let mut all = Vec::with_capacity(place.buildings.len());
            self.seen.clear();
            for (index, building) in place.buildings.iter().enumerate() {
                let (supply, kept) = read_at_supper(rules, place, index, prices, locks)?;
                self.seen.push((building.clone(), supply));
                all.push(kept);
            }
            self.protected_day = Some(all);
            self.stale = false;
            #[cfg(any(test, feature = "test-fixtures"))]
            {
                self.protected_day_builds += 1;
            }
            return Some(());
        };
        if self.stale {
            // Food leaves a building when a hold on it ends, so a building that has not changed has the same holds.
            let rows = self.seen.iter_mut().zip(protected).zip(&place.buildings);
            for (index, ((seen, protected), building)) in rows.enumerate() {
                if seen.0 != *building {
                    (seen.1, *protected) = read_at_supper(rules, place, index, prices, locks)?;
                    seen.0.clone_from(building);
                }
            }
            self.stale = false;
            #[cfg(debug_assertions)]
            self.check_as_new(rules, place, prices, locks);
        }
        Some(())
    }

    /// A building stands as it did when it was last read, with the same held in it. So what was read of it holds, whether it was read
    /// again just now or not.
    #[cfg(debug_assertions)]
    pub(super) fn check_unmoved(
        &self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
        index: usize,
    ) {
        let (seen, supply) = &self.seen[index];
        let building = &place.buildings[index];
        assert_eq!(seen, building, "a building changed and was not read again");
        let now = without_holds(rules, place, index, locks).expect("holds that fit");
        assert_eq!(
            supply.as_ref().unwrap_or(building),
            now.as_ref().unwrap_or(building),
            "what is held in a building changed and it was not read again"
        );
    }

    #[cfg(debug_assertions)]
    pub(super) fn check_all_unmoved(
        &self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
    ) {
        for index in 0..self.seen.len() {
            self.check_unmoved(rules, place, locks, index);
        }
    }

    /// What is kept of every building is what a fresh reading gives.
    #[cfg(debug_assertions)]
    fn check_as_new(
        &self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        prices: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
    ) {
        let whole = locks.supply_view(place, rules).expect("holds that fit");
        let protected = self.protected_day.as_ref().expect("what is kept back");
        for (index, (seen, supply)) in self.seen.iter().enumerate() {
            let fresh = read_at_supper(rules, place, index, prices, locks).expect("a building");
            assert_eq!(*supply, fresh.0, "a building without its holds");
            assert_eq!(protected[index], fresh.1);
            assert_eq!(*seen, place.buildings[index]);
            if let Some(supply) = supply {
                assert_eq!(*supply, whole.buildings[index]);
            }
        }
    }

    /// The food that a home holds at supper, beside what is held for others.
    pub(super) fn held_at_supper(
        &mut self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        prices: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        pop: usize,
        owners: &[Vec<u64>],
    ) -> Option<u128> {
        self.catch_up(rules, place, prices, locks)?;
        #[cfg(debug_assertions)]
        self.check_all_unmoved(rules, place, locks);
        let stock = locks.free_at_home(place, pop)?;
        let pantry = &place.pops.get(pop)?.consumption.pantry_kcal;
        let buildings = self.seen.iter().zip(&place.buildings);
        held_kcal_of(
            rules,
            (stock.as_slice(), pantry.as_slice()),
            (pop, place.pops.len()),
            buildings.map(|((_, supply), building)| supply.as_ref().unwrap_or(building)),
            owners,
            self.protected_day.as_ref()?,
        )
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
            #[cfg(any(test, feature = "test-fixtures"))]
            {
                self.protected_day_builds += 1;
            }
        }
        Some((self.locked_supply.as_ref()?, self.protected_day.as_deref()?))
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
        if self.homes_first {
            // A diet hangs on nobody's store, so the holds change nothing in it.
            return meal_diet(rules, next, pop, prices, culture);
        }
        if self.locked_supply.is_none() || sync_pop {
            self.ensure_locked_supply(rules, next, locks, pop)?;
        }
        let supply = self.locked_supply.as_ref()?;
        meal_diet(rules, supply, pop, prices, culture)
    }
}

/// A building without what is held in it, or none inside if nothing is.
#[expect(
    clippy::option_option,
    reason = "The outer option is a hold that does not fit; the inner one is a building with nothing held in it."
)]
fn without_holds(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    index: usize,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Option<Option<crate::BuildingState>> {
    if locks.is_empty() {
        return Some(None);
    }
    Some(
        match locks.building_supply_view_unchecked(place, index, rules)? {
            std::borrow::Cow::Borrowed(_) => None,
            std::borrow::Cow::Owned(supply) => Some(supply),
        },
    )
}

/// A building at supper: without what is held in it, or none if that is the building as it stands, and what it keeps back from its owners'
/// homes.
fn read_at_supper(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Option<(Option<crate::BuildingState>, Vec<u64>)> {
    let supply = without_holds(rules, place, index, locks)?;
    let building = supply.as_ref().unwrap_or(&place.buildings[index]);
    let mut kept = crate::one_building_protection(rules, place, building, index, prices).ok()?;
    crate::keep_no_fresh_food_for_keeping(rules, place, building, index, prices, &mut kept).ok()?;
    Some((supply, kept))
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
                good.ready_part(local.consumption.pantry_kcal.get(i).copied().unwrap_or(0)),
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
    for index in crate::storehouses(&next.buildings) {
        for good in 0..rules.goods.len() {
            let physical = *next.buildings[index]
                .storehouse_accounts
                .as_ref()?
                .pops
                .get(pop)?
                .get(good)?;
            let available = locks.account_available(index, pop, good, physical)?;
            let moved = draw(next, good, available)?;
            building_mutated |= moved != 0;
            take(
                rules,
                next,
                pop,
                Store::Account(index),
                good,
                moved,
                prices,
                locks,
            )?;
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
            let pool = crate::owner_turn::TurnPool::Free(good);
            let available = turn.most(owners.get(index)?, index, pool, available);
            let moved = draw(next, good, available)?;
            turn.took(index, pool, moved);
            building_mutated |= moved != 0;
            take(
                rules,
                next,
                pop,
                Store::Building(index),
                good,
                moved,
                prices,
                locks,
            )?;
        }
    }
    if let Some(index) = crate::storehouses(&next.buildings).next()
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
            let available = turn.right(index, good, available).unwrap_or(available);
            let moved = draw(next, good, available)?;
            turn.took(index, crate::owner_turn::TurnPool::Free(good), moved);
            building_mutated |= moved != 0;
            take(
                rules,
                next,
                pop,
                Store::Common(index),
                good,
                moved,
                prices,
                locks,
            )?;
            remaining_allowances[pop][good] = remaining_allowances[pop][good].checked_sub(moved)?;
        }
    }
    if building_mutated && let Some(cache) = cache {
        cache.invalidate();
    }
    Some(building_mutated)
}

/// A store besides its own from which a home takes food.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Store {
    /// The home's own account in a storehouse.
    Account(usize),
    /// A building that the home has a share in.
    Building(usize),
    /// The common store of a storehouse.
    Common(usize),
    /// The workers' part of the food in a building where the home works (CK-796).
    Workers(usize),
    /// The food that a building the home has a share in keeps for its recipes (CK-795).
    Recipes(usize),
}

/// Takes units that are already in the home's stock out of the store they came from, with their age.
#[expect(
    clippy::too_many_arguments,
    reason = "A take settles the stock, its age, its holds and its value together."
)]
pub(super) fn take(
    rules: &crate::Rules,
    next: &mut crate::PlaceState,
    pop: usize,
    store: Store,
    good: usize,
    moved: u64,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Option<()> {
    let key = u32::try_from(good).ok()?;
    let before = next.pops[pop].stock[good].checked_sub(moved)?;
    let into = &mut next.pops[pop].consumption.stock_spoilage;
    let (Store::Account(index)
    | Store::Building(index)
    | Store::Common(index)
    | Store::Recipes(index)) = store
    else {
        // The workers' part is opened with the home's pay: `workers_part::open_at_work`.
        return None;
    };
    let building = next.buildings.get_mut(index)?;
    if let Store::Account(_) = store {
        if moved != 0 {
            let physical = building.storehouse_accounts.as_ref()?.pops[pop][good];
            let owner = u32::try_from(pop).ok()?;
            let ages = &mut building.recipe_state.account_spoilage;
            let mut age = ages.get(&owner).cloned().unwrap_or_default();
            age.transfer(into, key, physical, moved, before, 1)?;
            if age.is_empty() {
                ages.remove(&owner);
            } else {
                ages.insert(owner, age);
            }
        }
        return crate::debit_storehouse(building, Some(pop), good, moved).ok();
    }
    if moved != 0 {
        let (physical, age) = if let Store::Common(_) = store {
            let common = &building.storehouse_accounts.as_ref()?.communal;
            (common[good], &mut building.recipe_state.communal_spoilage)
        } else {
            (
                building.stock[good],
                &mut building.recipe_state.stock_spoilage,
            )
        };
        age.transfer(into, key, physical, moved, before, 1)?;
    }
    let locked = locks.building_good_split(index, key)?;
    let ordinary = crate::daily_production::DrawSource::Ordinary;
    crate::daily_production::debit_building(building, good, moved, locked, ordinary)?;
    if let Store::Building(_) | Store::Recipes(_) = store {
        crate::workshop_earnings::taken_home(rules, building, good, moved, *prices.get(good)?)
            .ok()?;
    }
    Some(())
}

/// Whole kcal currently drawable from the pop's own store and pantry.
#[must_use]
pub fn drawable_kcal(rules: &crate::Rules, pop: &crate::PopState) -> Option<u128> {
    kcal_at_home(rules, &pop.stock, &pop.consumption.pantry_kcal)
}

pub(super) fn kcal_at_home(rules: &crate::Rules, stock: &[u64], pantry: &[u64]) -> Option<u128> {
    if stock.len() != rules.goods.len() || (!pantry.is_empty() && pantry.len() != rules.goods.len())
    {
        return None;
    }
    rules
        .goods
        .iter()
        .enumerate()
        .try_fold(0_u128, |sum, (i, good)| {
            let pantry = good.ready_part(pantry.get(i).copied().unwrap_or(0));
            if good.kcal == 0 && pantry != 0 {
                return None;
            }
            sum.checked_add(u128::from(stock[i]).checked_mul(u128::from(good.kcal))?)?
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

impl MealDiet {
    /// The entries of the diet, the foods of each in the order in which they fill a plate at supper: the one that keeps fewest days first,
    /// and then by their price for the taste (CK-793).
    pub(super) fn plate_order(&self, foods: &Foods) -> Vec<crate::diet_classes::Entry> {
        let mut entries = self.prepared.entries.clone();
        for entry in &mut entries {
            foods.order(&mut entry.members);
        }
        entries
    }

    /// What each entry, and each food under trial, lacks of `target` calories beside the `units` and the `pantry` that the home holds. Food
    /// that spoils counts as it does for the home's orders: no more than the entry eats of it at `daily` calories while it keeps.
    pub(super) fn lacks(
        &self,
        rules: &crate::Rules,
        foods: &Foods,
        target: u128,
        daily: u128,
        units: &[u64],
        pantry: &[u64],
    ) -> Option<Vec<Lack>> {
        let targets = self.targets(target)?;
        let mut entries = self.plate_order(foods);
        for (entry, target) in entries.iter_mut().zip(&targets.entries) {
            entry.shortfall = *target;
        }
        let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
        let rates = rules
            .goods
            .iter()
            .map(|good| good.spoil_ppm)
            .collect::<Vec<_>>();
        let whole = units.iter().map(|&units| units.into()).collect::<Vec<_>>();
        let opened = pantry.iter().map(|&kcal| kcal.into()).collect::<Vec<_>>();
        let daily = crate::diet_classes::daily_entry_use(
            daily,
            &self.prepared.weights,
            &self.knowledge,
            self.trial_pm,
            self.wealth_pm,
        )?;
        let keep = crate::diet_classes::KeepRoom {
            rates: &rates,
            daily: &daily,
        };
        let limits = vec![u128::MAX; kcal.len()];
        let assignment = crate::diet_classes::assign_held_with_other(
            &kcal,
            &whole,
            &opened,
            &limits,
            &entries,
            Some(keep),
        )?;
        let held = whole
            .iter()
            .zip(&kcal)
            .zip(&opened)
            .map(|((units, &kcal), opened): ((&u128, &u64), &u128)| {
                units.checked_mul(kcal.into())?.checked_add(*opened)
            })
            .collect::<Option<Vec<_>>>()?;
        let trials = crate::diet_classes::trial_shortfalls(&targets.trials, &held)?;
        let mut lacks = Vec::with_capacity(entries.len() + trials.len());
        for entry in assignment.entries {
            lacks.push(Lack {
                kcal: entry.shortfall,
                foods: entry.members,
            });
        }
        for trial in trials {
            lacks.push(Lack {
                kcal: trial.shortfall,
                foods: vec![trial.good],
            });
        }
        Some(lacks)
    }

    fn targets(&self, kcal: u128) -> Option<crate::diet_classes::GroupTargets> {
        crate::diet_classes::group_targets(
            kcal,
            &self.prepared.weights,
            &self.knowledge,
            self.trial_pm,
            self.wealth_pm,
        )
    }

    /// The usual plate of `intake` calories at the home's own supper (CK-797). `there` holds the units that the home has or may take, and
    /// `at_home` the calories that it has, opened or not.
    ///
    /// Each entry gets its share from its own foods. What they cannot fill goes first to what the plate is short of, out of the food at home;
    /// then to the other food at home, in proportion; and last to what the home may still take from its stores, as far as it has `room`.
    #[expect(
        clippy::too_many_arguments,
        reason = "The plate is made of the diet, the home's needs and its food together."
    )]
    pub(super) fn supper(
        &self,
        rules: &crate::Rules,
        foods: &Foods,
        needs: &Needs,
        intake: u128,
        there: &[u64],
        pantry: &[u64],
        at_home: &[u64],
        entries: &[crate::diet_classes::Entry],
        room: Room<'_>,
    ) -> Option<Vec<u64>> {
        let (rows, unclaimed) = claims(rules, there, pantry, entries)?;
        let members = entries
            .iter()
            .map(|entry| entry.members.clone())
            .collect::<Vec<_>>();
        let targets = self.targets(intake)?.entries;
        let goods = there.len();
        let filled = crate::diet_classes::fill_entries(intake, &targets, &rows, &members, goods)?;
        let mut eaten = filled.eaten;
        let mut larder = Larder {
            unclaimed: Vec::with_capacity(goods),
            spare: Vec::with_capacity(goods),
        };
        let mut away = Vec::with_capacity(goods);
        for good in 0..goods {
            // A home eats its own food before it takes from a store.
            let own = u128::from(at_home[good]);
            let claimed = eaten[good].checked_add(filled.spare[good])?;
            let claimed_own = own.min(claimed);
            larder.unclaimed.push(own - claimed_own);
            larder.spare.push(claimed_own - own.min(eaten[good]));
            let all = claimed.checked_add(unclaimed[good])?;
            away.push(all.checked_sub(own.max(eaten[good]))?);
        }
        let mut plate = eaten
            .iter()
            .map(|&kcal| u64::try_from(kcal).ok())
            .collect::<Option<Vec<_>>>()?;
        let gap = u64::try_from(filled.lacking).ok()?;
        if mend_gap(foods, needs, &mut plate, &mut larder, gap)? > 0 {
            eaten = plate.iter().map(|&kcal| kcal.into()).collect();
        }
        let left = eaten
            .iter()
            .try_fold(intake, |left, &kcal| left.checked_sub(kcal))?;
        let stocks = [&larder.unclaimed[..], &larder.spare];
        let left = crate::diet_classes::fill_in_proportion(&mut eaten, left, &stocks)?;
        from_stores::fill(rules, foods, &mut eaten, left, &away, at_home, room)?;
        eaten
            .into_iter()
            .map(|kcal| u64::try_from(kcal).ok())
            .collect()
    }

    /// The calories of each good in a meal of `intake`: each entry's share from its own foods, and what they cannot fill from the other
    /// food in `units` and `pantry`.
    pub(super) fn mix(
        &self,
        rules: &crate::Rules,
        intake: u128,
        units: &[u64],
        pantry: &[u64],
        entries: &[crate::diet_classes::Entry],
    ) -> Option<Vec<u128>> {
        let (rows, unassigned) = claims(rules, units, pantry, entries)?;
        let targets = self.targets(intake)?;
        let members = entries
            .iter()
            .map(|entry| entry.members.clone())
            .collect::<Vec<_>>();
        crate::diet_classes::meal_distribution(
            intake,
            &targets.entries,
            &rows,
            &members,
            &unassigned,
        )
    }
}

/// What each entry claims of the food in `units` and `pantry`, in calories by good, and what none of them does.
fn claims(
    rules: &crate::Rules,
    units: &[u64],
    pantry: &[u64],
    entries: &[crate::diet_classes::Entry],
) -> Option<(Vec<Vec<u128>>, Vec<u128>)> {
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let whole = units.iter().map(|&units| units.into()).collect::<Vec<_>>();
    let opened = pantry.iter().map(|&kcal| kcal.into()).collect::<Vec<_>>();
    let limits = vec![u128::MAX; kcal.len()];
    let assignment = crate::diet_classes::assign_held_with_other(
        &kcal, &whole, &opened, &limits, entries, None,
    )?;
    let rows = crate::diet_classes::meal_rows(&assignment, &kcal, pantry)?;
    let mut unclaimed = Vec::with_capacity(kcal.len());
    for (good, (units, opened)) in whole.iter().zip(&opened).enumerate() {
        let held = units.checked_mul(kcal[good].into())?.checked_add(*opened)?;
        let claimed = rows
            .iter()
            .try_fold(0_u128, |sum, row| sum.checked_add(row[good]))?;
        unclaimed.push(held.checked_sub(claimed)?);
    }
    Some((rows, unclaimed))
}

pub(crate) fn meal_diet(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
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
    let (target, _) = crate::food_total(rules, place, pop_index).ok()?;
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
        let pantry = good.ready_part(next.consumption.pantry_kcal[i]);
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
        let units = &next.stock;
        let pantry: Vec<_> =
            crate::food_plan::ready_pantry(rules, &next.consumption.pantry_kcal).collect();
        diet.mix(rules, intake, units, &pantry, &diet.prepared.entries)?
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

/// Whether a trip brings this pop food home: one that has traded or turned back.
pub(super) fn brings_food_home(trip: &crate::Expedition, pop: usize) -> bool {
    trip.trader as usize == pop && (trip.traded || trip.phase == crate::Phase::Homeward)
}

/// Food in a trip's cargo, without its supplies, in whole kcal.
pub(super) fn cargo_kcal(rules: &crate::Rules, trip: &crate::Expedition) -> Option<u128> {
    if trip.cargo.len() != rules.goods.len() {
        return None;
    }
    rules
        .goods
        .iter()
        .zip(&trip.cargo)
        .try_fold(0_u128, |sum, (good, &units)| {
            sum.checked_add(u128::from(units).checked_mul(u128::from(good.kcal))?)
        })
}

/// Per-place precomputed ownership shares and supply protection, reused across all pops in a place
/// to avoid redundant O(pops * buildings) recomputation when building read-only food views.
#[derive(Clone, Debug)]
pub struct PlaceFoodContext {
    owners: Vec<Vec<u64>>,
    protected: Vec<Vec<u64>>,
    /// The stores less what others hold of them, if anything is held.
    free: Option<FreeStores>,
    /// What they hold, where a home's food plan must know it too (CK-894).
    locks: Option<crate::contracts::PlaceEstateLocks>,
}

/// The stores of a place less what is held of them. It has only the buildings that something is held of.
#[derive(Clone, Debug)]
struct FreeStores {
    buildings: Vec<Option<crate::BuildingState>>,
    /// The households' own stores, for those that something is held of.
    pops: BTreeMap<usize, Vec<u64>>,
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
        Some(Self {
            owners,
            protected,
            free: None,
            locks: None,
        })
    }

    /// [`Self::new`] for the food that is left when `locks` have had theirs, as [`crate::contracts::PlaceEstateLocks::supply_view`]
    /// leaves it, without a copy of the whole place. Locks that do not fit the place's stores count for nothing.
    #[must_use]
    pub fn with_locks(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Option<Self> {
        if locks.is_empty() || locks.validate_against(place, rules).is_none() {
            return Self::new(rules, place);
        }
        let mut memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        crate::ownership_shares::owner_shares_readonly_all_into(
            place,
            crate::ownership_shares::OwnershipRead::Contract,
            &mut memo,
        )
        .ok()?;
        let mut protected = Vec::with_capacity(place.buildings.len());
        let mut buildings = Vec::with_capacity(place.buildings.len());
        for index in 0..place.buildings.len() {
            let view = locks.building_supply_view_unchecked(place, index, rules)?;
            protected.push(
                crate::one_building_protection(rules, place, &view, index, &place.prices_milli)
                    .ok()?,
            );
            buildings.push(match view {
                std::borrow::Cow::Borrowed(_) => None,
                std::borrow::Cow::Owned(view) => Some(view),
            });
        }
        Some(Self {
            owners: memo.into_shares(),
            protected,
            free: Some(FreeStores {
                buildings,
                pops: locks.free_personal_stocks(place)?,
            }),
            locks: crate::food_plan::milling_active(rules).then(|| locks.clone()),
        })
    }

    /// Food held by `pop` using the precomputed ownership shares and supply protection.
    #[must_use]
    pub fn held_kcal(
        &self,
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Option<u128> {
        let Some(free) = &self.free else {
            return held_kcal_with_protected(rules, place, pop, &self.owners, &self.protected);
        };
        let person = place.pops.get(pop)?;
        let stock = free.pops.get(&pop).unwrap_or(&person.stock);
        let buildings = place
            .buildings
            .iter()
            .zip(&free.buildings)
            .map(|(whole, free)| free.as_ref().unwrap_or(whole));
        held_kcal_of(
            rules,
            (stock, &person.consumption.pantry_kcal),
            (pop, place.pops.len()),
            buildings,
            &self.owners,
            &self.protected,
        )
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
        let told = self.locks.as_ref().map(|locks| {
            let mut place = place.clone();
            place.food_day.tell_locks(locks.clone());
            place
        });
        let place = told.as_ref().unwrap_or(place);
        super::food_ahead::year_ahead(rules, place, pop_index, today, burn, daily_eaten, held)
    }
}

/// Project food for the year at the start of each coming month, as the household's figure in whole millionths (CK-786). Uses the
/// records' monthly receipts, today's intake and known cargo arrivals.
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
    let context = match place
        .food_day
        .holds()
        .filter(|_| crate::food_plan::milling_active(rules))
    {
        Some(locks) => PlaceFoodContext::with_locks(rules, place, locks)?,
        None => PlaceFoodContext::new(rules, place)?,
    };
    let held = context.held_kcal(rules, place, pop_index)?;
    super::food_ahead::year_ahead(rules, place, pop_index, today, burn, daily_eaten, held)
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
    held_kcal_of(
        rules,
        (
            person.stock.as_slice(),
            person.consumption.pantry_kcal.as_slice(),
        ),
        (pop, place.pops.len()),
        place.buildings.iter(),
        owners,
        protected,
    )
}

/// The same of a home with this stock and pantry, one of so many in its place, and these buildings.
fn held_kcal_of<'a>(
    rules: &crate::Rules,
    (stock, pantry): (&[u64], &[u64]),
    (pop, pops): (usize, usize),
    buildings: impl ExactSizeIterator<Item = &'a crate::BuildingState>,
    owners: &[Vec<u64>],
    protected: &[Vec<u64>],
) -> Option<u128> {
    if stock.len() != rules.goods.len()
        || (!pantry.is_empty() && pantry.len() != rules.goods.len())
        || owners.len() != buildings.len()
    {
        return None;
    }
    let mut whole = 0_u128;
    // Thousandths of a kcal from the shares of communal stocks.
    let mut shared = 0_u128;
    for (index, good) in rules.goods.iter().enumerate() {
        whole = whole.checked_add(u128::from(stock[index]).checked_mul(u128::from(good.kcal))?)?;
        let opened = pantry.get(index).copied().unwrap_or(0);
        whole = whole.checked_add(u128::from(good.ready_part(opened)))?;
    }
    for (building_index, (building, shares)) in buildings.zip(owners).enumerate() {
        if shares.len() != pops || building.stock.len() != rules.goods.len() {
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

/// The food to keep at hand: what the household needs today to last to each of its days (`FoodAhead::needed`), bounded by 60 and 365
/// days' burn, in whole kcal.
#[must_use]
pub fn food_target(rules: &FoodEnergyRules, burn: u64, needed: i128) -> Option<u128> {
    if !rules.valid() {
        return None;
    }
    let annual = i128::from(burn).checked_mul(i128::from(rules.forecast_days))?;
    let minimum = i128::from(burn).checked_mul(i128::from(rules.target_min_days))?;
    u128::try_from(needed.clamp(minimum, annual)).ok()
}

/// Food target when everyone is away uses 60 days of their at-home burn.
#[must_use]
pub fn household_target(
    rules: &FoodEnergyRules,
    burn: u64,
    all_home: u64,
    ahead: &super::FoodAhead,
) -> Option<u128> {
    if !rules.valid() {
        return None;
    }
    if burn == 0 {
        u128::from(all_home).checked_mul(u128::from(rules.target_min_days))
    } else {
        food_target(rules, burn, ahead.needed(burn)?)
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
