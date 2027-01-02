//! What buildings order for repairs and workshop materials, and what a household may pay for them with (CK-659).

use super::{BuildingParts, DataError, PlaceEstateLocks, PlaceState, Rules, missing_data};
use super::{mul_div_floor, own_supply::Limits};
use crate::{food_lots::FoodLots, food_plan::FOOD_DAYS_KEPT, food_plan::HomePlan};

fn overflow() -> DataError {
    missing_data("market.repairs".into(), "repair order overflow")
}

/// The food, fuel and clothing a household keeps when it pays for repairs, or for tools. Trade does not change them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Floors {
    pub(crate) food_kcal: u128,
    /// The days for which it keeps food, and what it burns on each. Where grain must be milled its food plan says what that takes, whenever
    /// something is offered or paid (CK-894).
    food: (u64, u64),
    pub(crate) fuel_milli: u128,
    pub(crate) clothing_tenths: u128,
    /// The good bought as a tool for work, if it is one. A household short of food still pays for that with what is no food, and never
    /// with the good itself (CK-833).
    tool: Option<usize>,
}

impl Floors {
    /// The payer's food plan as the place stands now. What estates hold the place knows itself. None where no grain must be milled.
    fn plan(
        &self,
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: Option<&FoodLots>,
    ) -> Result<Option<std::sync::Arc<HomePlan>>, DataError> {
        if !crate::food_plan::milling_active(rules) {
            return Ok(None);
        }
        crate::food_plan::home::plan_of_burning(rules, place, pop, lots, None, self.food.1)
            .map(Some)
    }

    /// Whether the payer can give all of this basket and still eats on all the days for which it keeps food. One that is short already gives
    /// no food at all. `lots` is what the market has left of its food in the buildings.
    pub(crate) fn allow(
        &self,
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        basket: &[(usize, u64)],
        lots: Option<&FoodLots>,
    ) -> Result<bool, DataError> {
        if !crate::food_plan::milling_active(rules) {
            return Ok(true);
        }
        let food = basket.iter().filter(|row| rules.goods[row.0].kcal > 0);
        let food: Vec<_> = food.copied().collect();
        if food.is_empty() {
            return Ok(true);
        }
        let plan = self.plan(rules, place, pop, lots)?;
        plan.map_or(Ok(true), |plan| {
            crate::food_plan::home::feeds_home(&plan, self.food.0, &food)
        })
    }

    pub(crate) fn new(rules: &Rules, place: &PlaceState, pop: usize) -> Result<Self, DataError> {
        Self::keeping(rules, place, pop, FOOD_DAYS_KEPT, None)
    }

    /// What it keeps when it pays for a `tool`: the same fuel and clothing, and food for the `days` to the harvest.
    pub(crate) fn for_tool(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        (tool, days): (usize, u64),
    ) -> Result<Self, DataError> {
        Self::keeping(rules, place, pop, days, Some(tool))
    }

    fn keeping(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        food_days: u64,
        tool: Option<usize>,
    ) -> Result<Self, DataError> {
        let household = &place.pops[pop];
        let mut burn = crate::food_energy::household_burn(rules, place, pop)
            .ok_or_else(overflow)?
            .total;
        if burn == 0 {
            burn = crate::food_energy::all_home_burn(rules, place, pop).ok_or_else(overflow)?;
        }
        let clothing =
            u128::from(crate::clothing::daily_need(&household.cells).ok_or_else(overflow)?) * 365;
        let near = |year: u128, share_pm: u16| {
            mul_div_floor(year, u128::from(share_pm), 1000).ok_or_else(overflow)
        };
        Ok(Self {
            food_kcal: u128::from(burn) * u128::from(food_days),
            food: (food_days, burn),
            fuel_milli: near(
                crate::fuel::fuel_year_target(rules, place, household)?,
                rules.fuel_near_pm,
            )?,
            clothing_tenths: near(clothing, rules.clothing_near_pm)?,
            tool,
        })
    }
}

/// What one household may pay for repairs or tools with.
pub(crate) struct Purse {
    /// Units from its own store and storehouse account, by good.
    pub(crate) own: Vec<u128>,
    /// Those and its part of its buildings' spare goods, by good.
    pub(crate) all: Vec<u128>,
}

impl Purse {
    /// Works the list out from what the household holds now, excluding first foods from repair/tool payments (CK-834), or gives
    /// nothing when it is short of food, fuel or clothing. For a tool, a household short of food has a list without any.
    ///
    /// All of the list can be given at once and the household still keeps its floors. Where grain must be milled that need not be so for each
    /// part of it, so a basket is tried again when it is paid.
    pub(crate) fn new(
        rules: &Rules,
        place: &PlaceState,
        locks: &PlaceEstateLocks,
        parts: &BuildingParts,
        pop: usize,
        floors: Floors,
    ) -> Result<Option<Self>, DataError> {
        Self::new_with_exclusions(rules, place, locks, parts, pop, floors, true)
    }

    fn new_with_exclusions(
        rules: &Rules,
        place: &PlaceState,
        locks: &PlaceEstateLocks,
        parts: &BuildingParts,
        pop: usize,
        floors: Floors,
        exclude_first_foods: bool,
    ) -> Result<Option<Self>, DataError> {
        let (stock, mut own) = available_own(place, locks, pop)?;
        let household = &place.pops[pop];
        let state = &household.consumption;
        let kcal = |good: usize| u128::from(rules.goods[good].kcal);
        let opened = crate::food_plan::ready_pantry(rules, &state.pantry_kcal).map(u128::from);
        let mut food = opened.sum::<u128>();
        for (good, &units) in own.iter().enumerate() {
            food = units
                .checked_mul(kcal(good))
                .and_then(|energy| food.checked_add(energy))
                .ok_or_else(overflow)?;
        }
        let comfort = u128::from(state.comfort_milli);
        let fuel = crate::fuel::fuel_holding(rules, &stock, state.hearth_milli)?;
        let worn = household.clothing_state.balance_tenths;
        let clothing = crate::clothing::holding(rules, &stock, worn)?;
        let plan = floors.plan(rules, place, pop, Some(parts.food.left()))?;
        let hungry = match &plan {
            Some(plan) => !crate::food_plan::home::feeds_home(plan, floors.food.0, &[])?,
            None => food < floors.food_kcal,
        };
        if (hungry && floors.tool.is_none())
            || fuel.saturating_sub(comfort) < floors.fuel_milli
            || clothing < floors.clothing_tenths
        {
            return Ok(None);
        }

        let excluded = if exclude_first_foods {
            parts.first_food_mends(pop, own.len())?
        } else {
            vec![false; own.len()]
        };
        let prices = &place.prices_milli;
        let foods = (0..own.len()).filter(|&good| kcal(good) > 0 && !excluded[good]);
        let mut foods = foods.collect::<Vec<_>>();
        foods.sort_by(|&a, &b| {
            (u128::from(prices[b]) * kcal(a))
                .cmp(&(u128::from(prices[a]) * kcal(b)))
                .then(a.cmp(&b))
        });
        // The units of each food that may be given, where the food plan says it: of its own and of its parts in the buildings.
        let mut most = vec![u128::MAX; own.len()];
        if let Some(plan) = &plan {
            let mut given = Vec::with_capacity(foods.len());
            for &good in &foods {
                let parts = parts.spare.iter().map(|building| building[pop][good]);
                let units = parts.sum::<u128>().checked_add(own[good]);
                let units = if hungry { Some(0) } else { units };
                let units = u64::try_from(units.ok_or_else(overflow)?).unwrap_or(u64::MAX);
                let units =
                    crate::food_plan::home::most_to_give(plan, floors.food.0, &given, good, units)?;
                most[good] = units.into();
                own[good] = own[good].min(most[good]);
                given.push((good, units));
            }
        } else {
            let mut free = food.saturating_sub(floors.food_kcal);
            for &good in &foods {
                own[good] = own[good].min(free / kcal(good));
                free -= own[good] * kcal(good);
            }
        }
        let kept = floors.fuel_milli.checked_add(comfort);
        let kept = kept.ok_or_else(overflow)?;
        let fuel = crate::fuel::fuel_spare(rules, &stock, state.hearth_milli, kept, prices)?;
        let clothing = crate::clothing::spare(rules, &stock, worn, floors.clothing_tenths, prices)?;
        for (good, item) in rules.goods.iter().enumerate() {
            if item.category_supplied("fuel", 1) > 0 {
                own[good] = own[good].min(u128::from(fuel[good]));
            }
            if item.clothing_person_days > 0 {
                own[good] = own[good].min(u128::from(clothing[good]));
            }
            if item.is_unmilled() {
                own[good] = own[good].saturating_sub(parts.kept_grain(pop, good)?);
            }
            if excluded[good] {
                own[good] = 0;
            }
        }

        let live = crate::live_species(rules);
        let mut all = own.clone();
        for building in &parts.spare {
            for (good, &part) in building[pop].iter().enumerate() {
                if !excluded[good] && live[good].is_none() && !(hungry && kcal(good) > 0) {
                    all[good] = all[good].checked_add(part).ok_or_else(overflow)?;
                }
            }
        }
        for (units, most) in all.iter_mut().zip(most) {
            *units = (*units).min(most);
        }
        if let Some(tool) = floors.tool {
            own[tool] = 0;
            all[tool] = 0;
        }
        let mut list = Self { own, all };
        if let Some(plan) = plan.filter(|_| !hungry) {
            list.leave_fed(&plan, floors.food.0, foods)?;
        }
        Ok(Some(list))
    }

    /// Tries the list again, as it may have become less than what was tried. While it does not pass, the cheapest of the `foods` goes off it:
    /// they come with the dearest first.
    fn leave_fed(
        &mut self,
        plan: &HomePlan,
        days: u64,
        mut foods: Vec<usize>,
    ) -> Result<(), DataError> {
        while !foods.is_empty() {
            let list = foods.iter().map(|&good| {
                let units = u64::try_from(self.all[good]).map_err(|_| overflow());
                Ok((good, units?))
            });
            let list = list.collect::<Result<Vec<_>, DataError>>()?;
            if crate::food_plan::home::feeds_home(plan, days, &list)? {
                break;
            }
            if let Some(good) = foods.pop() {
                self.own[good] = 0;
                self.all[good] = 0;
            }
        }
        Ok(())
    }

    /// The list at base prices, in thousandths, as the day's budgets are counted.
    fn worth(&self, rules: &Rules) -> Result<u128, DataError> {
        self.all
            .iter()
            .zip(&rules.goods)
            .try_fold(0, |sum, (&units, item)| {
                base_value(units, item.base_price).and_then(|value| value.checked_add(sum))
            })
            .ok_or_else(overflow)
    }
}

fn base_value(units: u128, base_price: u64) -> Option<u128> {
    units.checked_mul(u128::from(base_price))?.checked_mul(1000)
}

/// Goods one building lacks for repairs, a workshop's month, a month of work or a church's services, and the owner who pays for them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RepairOrder {
    pub(crate) building: usize,
    pub(crate) good: usize,
    pub(crate) units: u64,
    pub(crate) payer: usize,
    /// The payer's list at base prices, in thousandths.
    pub(crate) worth: u128,
    pub(crate) floors: Floors,
}

/// A building's view as its orders count it: at a storehouse the common stock alone, and the repair reserve credited to the repair.
fn credited_view(
    rules: &Rules,
    place_building: &crate::BuildingState,
    supply_building: &crate::BuildingState,
) -> Result<crate::BuildingState, DataError> {
    let mut view = supply_building.clone();
    if let Some(communal) = view
        .storehouse_accounts
        .as_ref()
        .map(|accounts| accounts.communal.clone())
    {
        view.stock = communal;
    }
    crate::supply::credit_repair_reserve(rules, &mut view, place_building)?;
    Ok(view)
}

fn building_repair_limits(
    rules: &Rules,
    place_building: &crate::BuildingState,
    supply_building: &crate::BuildingState,
    supply_year: u16,
    prices: &[u64],
    wants: &[u64],
) -> Result<Limits, DataError> {
    let view_building = credited_view(rules, place_building, supply_building)?;
    let mut limits = Limits::new_for_building(
        rules,
        place_building,
        &view_building,
        supply_year,
        prices,
        wants,
    )?;
    limits.leave_out_fuel_for_repairs(rules);
    Ok(limits)
}

/// Who pays for a building's orders: of the owners who are not short, the one whose list is worth most.
struct Payers<'a> {
    rules: &'a Rules,
    place: &'a PlaceState,
    locks: &'a PlaceEstateLocks,
    parts: &'a BuildingParts,
    /// The good bought as a tool and the days of food its payer keeps, in the turn for tools (CK-833).
    tool: Option<(usize, u64)>,
    /// Whether first-food mends are withheld from payment (repairs and tools, CK-834).
    exclude_first_foods: bool,
    /// What was worked out by household: the worth of its list and what it keeps, or nothing for one that is short.
    known: std::collections::BTreeMap<usize, Option<(u128, Floors)>>,
    owners: crate::ownership_shares::ReadonlyMemo,
}

impl<'a> Payers<'a> {
    fn new(
        rules: &'a Rules,
        place: &'a PlaceState,
        locks: &'a PlaceEstateLocks,
        parts: &'a BuildingParts,
        exclude_first_foods: bool,
    ) -> Self {
        Self {
            rules,
            place,
            locks,
            parts,
            tool: None,
            exclude_first_foods,
            known: std::collections::BTreeMap::new(),
            owners: crate::ownership_shares::ReadonlyMemo::new(
                place.buildings.len(),
                place.pops.len(),
            ),
        }
    }

    /// The worth of the payer's list, the payer and what it keeps.
    fn of(&mut self, building: usize) -> Result<Option<(u128, usize, Floors)>, DataError> {
        let (rules, place) = (self.rules, self.place);
        let shares = crate::ownership_shares::owner_shares_readonly_cached(
            place,
            building,
            &mut self.owners,
        )?;
        let mut best: Option<(u128, usize, Floors)> = None;
        for pop in (0..shares.len()).filter(|&pop| shares[pop] > 0) {
            let known = if let Some(&known) = self.known.get(&pop) {
                known
            } else {
                let floors = match self.tool {
                    Some(tool) => Floors::for_tool(rules, place, pop, tool)?,
                    None => Floors::new(rules, place, pop)?,
                };
                let purse = Purse::new_with_exclusions(
                    rules,
                    place,
                    self.locks,
                    self.parts,
                    pop,
                    floors,
                    self.exclude_first_foods,
                )?;
                let worth = purse.map(|purse| purse.worth(rules)).transpose()?;
                let known = worth.map(|worth| (worth, floors));
                self.known.insert(pop, known);
                known
            };
            if let Some((worth, floors)) = known
                && best.is_none_or(|(most, _, _)| worth > most)
            {
                best = Some((worth, pop, floors));
            }
        }
        Ok(best)
    }
}

/// One order for each church that is short of its month of light and has an owner who can pay: for the first light to burn that the payer
/// `may_buy` and the church has room for, as far as that room goes (CK-801). A payer may buy only goods that are `wanted`.
pub(crate) fn light_orders(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    wanted: impl Fn(usize) -> bool,
    may_buy: impl Fn(usize, usize) -> bool,
) -> Result<Vec<RepairOrder>, DataError> {
    let base_prices: Vec<u64> = rules.goods.iter().map(|item| item.base_price).collect();
    let mut payers = Payers::new(rules, place, locks, parts, false);
    let mut orders = Vec::new();
    for (building, lamps) in crate::church_light::lamps(rules, place)? {
        let mut lights = crate::church_light::orders(rules, place, locks, building, lamps)?;
        lights.retain(|&(good, _)| wanted(good));
        if lights.is_empty() {
            continue;
        }
        let Some((worth, payer, floors)) = payers.of(building)? else {
            continue;
        };
        let capacity = crate::receipt_capacity_ml(rules, &place.buildings[building])?;
        let mut room = crate::storage_capacity::BuildingRoomContext::new(
            rules,
            place,
            building,
            capacity,
            &base_prices,
        );
        for (good, missing) in lights {
            if !may_buy(payer, good) {
                continue;
            }
            let units = room.room(rules, good, missing)?;
            if units > 0 {
                orders.push(RepairOrder {
                    building,
                    good,
                    units,
                    payer,
                    worth,
                    floors,
                });
                break;
            }
        }
    }
    Ok(orders)
}

/// One order for each building that has work for tools and no whole one left: for a month of that work, as far as its plan wants them, it
/// has room and an owner can pay (CK-833).
#[cfg(test)]
pub(crate) fn tool_orders(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    wanted: impl Fn(usize) -> bool,
) -> Result<Vec<RepairOrder>, DataError> {
    tool_orders_with_plans(rules, place, locks, parts, None, wanted)
}

pub(crate) fn tool_orders_with_plans(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    prebuilt_plans: Option<&[crate::budget::PaidPlan]>,
    wanted: impl Fn(usize) -> bool,
) -> Result<Vec<RepairOrder>, DataError> {
    let prices = &place.prices_milli;
    let Some((good, supply)) =
        crate::supply::work_tool(rules, prices)?.filter(|&(good, _)| wanted(good))
    else {
        return Ok(Vec::new());
    };
    let date = place
        .now
        .date()
        .map_err(|_| missing_data("market.tools".into(), "invalid date"))?;
    let days = crate::food_energy::days_to_harvest(rules, date).ok_or_else(overflow)?;
    let mut payers = Payers {
        tool: Some((good, days)),
        ..Payers::new(rules, place, locks, parts, true)
    };
    let base_prices: Vec<u64> = rules.goods.iter().map(|item| item.base_price).collect();
    let mut locks_validated = false;
    let mut orders = Vec::new();
    for (building, here) in place.buildings.iter().enumerate() {
        if here.level_records.is_empty() {
            continue;
        }
        let cached_plan = prebuilt_plans
            .and_then(|rows| rows.get(building))
            .and_then(|row| row.as_ref().map(|(_, p)| p));
        let (cache_place, bview) =
            repair_building_view(rules, place, None, locks, &mut locks_validated, building)?;
        let missing = crate::supply::month_of_work_tools(
            rules,
            &credited_view(rules, here, &bview)?,
            here,
            cache_place.supply_year,
            prices,
            (good, &supply),
        )?;
        if missing == 0 {
            continue;
        }
        let missing = if let Some(plan) = cached_plan {
            plan.wants[good].min(missing)
        } else {
            let plan = crate::budget::building_plan_for_view(
                rules,
                place,
                cache_place,
                std::borrow::Cow::Borrowed(&bview),
                building,
                prices,
            )?;
            plan.map_or(0, |plan| plan.wants[good].min(missing))
        };
        if missing == 0 {
            continue;
        }
        let Some((worth, payer, floors)) = payers.of(building)? else {
            continue;
        };
        let capacity = crate::receipt_capacity_ml(rules, here)?;
        let mut room = crate::storage_capacity::BuildingRoomContext::new(
            rules,
            place,
            building,
            capacity,
            &base_prices,
        );
        let units = room.room(rules, good, missing)?;
        if units > 0 {
            orders.push(RepairOrder {
                building,
                good,
                units,
                payer,
                worth,
                floors,
            });
        }
    }
    Ok(orders)
}

/// Every building's orders for the `wanted` goods, as far as it has room and an owner can pay, by building and then good.
#[cfg(test)]
pub(crate) fn repair_orders(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    wanted: impl Fn(usize) -> bool,
) -> Result<Vec<RepairOrder>, DataError> {
    repair_orders_with_supply(rules, place, None, locks, parts, true, None, None, wanted)
}

pub(crate) fn repair_orders_with_plans(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    prebuilt_plans: Option<&[crate::budget::PaidPlan]>,
    wanted: impl Fn(usize) -> bool,
) -> Result<Vec<RepairOrder>, DataError> {
    repair_orders_with_supply(
        rules,
        place,
        None,
        locks,
        parts,
        true,
        prebuilt_plans,
        None,
        wanted,
    )
}

fn repair_building_view<'a>(
    rules: &Rules,
    place: &'a PlaceState,
    prebuilt_supply: Option<&'a PlaceState>,
    locks: &PlaceEstateLocks,
    locks_validated: &mut bool,
    building: usize,
) -> Result<(&'a PlaceState, std::borrow::Cow<'a, crate::BuildingState>), DataError> {
    if let Some(supply) = prebuilt_supply {
        return Ok((
            supply,
            std::borrow::Cow::Borrowed(&supply.buildings[building]),
        ));
    }
    if locks.is_empty() {
        return Ok((
            place,
            std::borrow::Cow::Borrowed(&place.buildings[building]),
        ));
    }
    if !*locks_validated {
        locks
            .validate_against(place, rules)
            .ok_or_else(|| missing_data("market.repairs".into(), "invalid estate locks"))?;
        *locks_validated = true;
    }
    let view = locks
        .building_supply_view_unchecked(place, building, rules)
        .ok_or_else(|| missing_data("market.repairs".into(), "invalid estate locks"))?;
    Ok((place, view))
}

fn available_own(
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    pop: usize,
) -> Result<(Vec<u64>, Vec<u128>), DataError> {
    let invalid = || missing_data("market.repairs".into(), "invalid estate locks");
    let household = &place.pops[pop];
    let stock = household
        .stock
        .iter()
        .enumerate()
        .map(|(good, &held)| locks.personal_available(pop, good, held))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(invalid)?;
    let mut own = stock.iter().copied().map(u128::from).collect::<Vec<_>>();
    for (index, building) in place.buildings.iter().enumerate() {
        let Some(accounts) = &building.storehouse_accounts else {
            continue;
        };
        for (good, &held) in accounts.pops[pop].iter().enumerate() {
            let free = locks.account_available(index, pop, good, held);
            own[good] += u128::from(free.ok_or_else(invalid)?);
        }
    }
    Ok((stock, own))
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Optional prebuilt plans and budgets filter avoid redundant building plan and repair-limit work."
)]
fn repair_orders_with_supply(
    rules: &Rules,
    place: &PlaceState,
    prebuilt_supply: Option<&PlaceState>,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    exclude_first_foods: bool,
    prebuilt_plans: Option<&[crate::budget::PaidPlan]>,
    budgets_filter: Option<&[u128]>,
    wanted: impl Fn(usize) -> bool,
) -> Result<Vec<RepairOrder>, DataError> {
    let prices = &place.prices_milli;
    // Validating locks and building single-building supply views wait for a building with a payer.
    let mut locks_validated = false;
    let mut orders = Vec::new();
    let mut payers = Payers::new(rules, place, locks, parts, exclude_first_foods);
    let base_prices: Vec<u64> = rules.goods.iter().map(|item| item.base_price).collect();
    for building in 0..place.buildings.len() {
        let cached_plan = prebuilt_plans
            .and_then(|rows| rows.get(building))
            .and_then(|row| row.as_ref().map(|(_, p)| p));
        let Some((worth, payer, floors)) = payers.of(building)? else {
            continue;
        };
        let (cache_place, bview) = repair_building_view(
            rules,
            place,
            prebuilt_supply,
            locks,
            &mut locks_validated,
            building,
        )?;
        let owned_plan;
        let plan = if let Some(plan) = cached_plan {
            plan
        } else {
            let Some(p) = crate::budget::building_plan_for_view(
                rules,
                place,
                cache_place,
                std::borrow::Cow::Borrowed(&bview),
                building,
                prices,
            )?
            else {
                continue;
            };
            owned_plan = p;
            &owned_plan
        };
        if !(0..plan.wants.len()).any(|good| plan.wants[good] > 0 && wanted(good)) {
            continue;
        }
        // Only skip zero-limit (`worth <= budgets[payer]`) repair-limit work for non-craft
        // buildings (where `Month::None` has no fallible `WorkshopMonth::room` check) when the
        // building's plan was already validated against this exact view and both repair-reserve
        // and receipt capacity checks succeed in the same precedence order as the uncached path.
        if cached_plan.is_some()
            && !crate::is_craft_workshop(&place.buildings[building].kind)
            && budgets_filter.is_some_and(|b| worth <= b[payer])
        {
            if bview.condition.repair_intent.is_some()
                && let Some(reserve) = place.buildings[building]
                    .condition
                    .repair_reserve
                    .get(&crate::building_condition::RepairSource::Building)
            {
                for &index in reserve.keys() {
                    let index = usize::try_from(index)
                        .map_err(|_| missing_data("supply.repair".into(), "good index overflow"))?;
                    if rules.goods.get(index).is_none() {
                        return Err(missing_data(
                            "supply.repair".into(),
                            "unknown reserved good",
                        ));
                    }
                }
            }
            let _ = crate::receipt_capacity_ml(rules, &place.buildings[building])?;
            continue;
        }
        let mut limits = building_repair_limits(
            rules,
            &place.buildings[building],
            &bview,
            cache_place.supply_year,
            prices,
            &plan.wants,
        )?;
        let capacity = crate::receipt_capacity_ml(rules, &place.buildings[building])?;
        let mut room_ctx = None;
        for (good, &want) in plan.wants.iter().enumerate() {
            let missing = want.min(limits.room(good)?);
            limits.count(good, missing)?;
            if missing == 0 || !wanted(good) {
                continue;
            }
            let ctx = room_ctx.get_or_insert_with(|| {
                crate::storage_capacity::BuildingRoomContext::new(
                    rules,
                    place,
                    building,
                    capacity,
                    &base_prices,
                )
            });
            let units = ctx.room(rules, good, missing)?;
            if units > 0 {
                orders.push(RepairOrder {
                    building,
                    good,
                    units,
                    payer,
                    worth,
                    floors,
                });
            }
        }
    }
    Ok(orders)
}

/// The units by good that the morning's orders gain from repairs the day's `budgets` do not pay for (C4).
///
/// Whatever a budget already pays for of a good for a building counts towards that building's order, whoever pays and whatever for.
#[cfg(test)]
pub(crate) fn extra_demand(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    funded: &[Vec<crate::budget::Want>],
    budgets: &[u128],
) -> Result<Vec<u128>, DataError> {
    extra_demand_with_supply_and_plans(rules, place, None, locks, parts, funded, budgets, None)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Optional prebuilt plans avoid redundant building plan calculation."
)]
pub(crate) fn extra_demand_with_supply_and_plans(
    rules: &Rules,
    place: &PlaceState,
    prebuilt_supply: Option<&PlaceState>,
    locks: &PlaceEstateLocks,
    parts: &BuildingParts,
    funded: &[Vec<crate::budget::Want>],
    budgets: &[u128],
    prebuilt_plans: Option<&[crate::budget::PaidPlan]>,
) -> Result<Vec<u128>, DataError> {
    let mut paid = std::collections::BTreeMap::<(usize, usize), u128>::new();
    for row in funded.iter().flatten() {
        if let crate::budget::Destination::BuildingInput { building, good } = row.destination {
            *paid.entry((building, good)).or_default() += row.funded;
        }
    }
    let mut orders = repair_orders_with_supply(
        rules,
        place,
        prebuilt_supply,
        locks,
        parts,
        false,
        prebuilt_plans,
        Some(budgets),
        |_| true,
    )?;
    let mut values = vec![0_u128; place.pops.len()];
    for order in &mut orders {
        let already = paid.get(&(order.building, order.good)).copied();
        let already = u64::try_from(already.unwrap_or(0)).unwrap_or(u64::MAX);
        order.units = order.units.saturating_sub(already);
        values[order.payer] = base_value(order.units.into(), rules.goods[order.good].base_price)
            .and_then(|value| values[order.payer].checked_add(value))
            .ok_or_else(overflow)?;
    }
    let mut extra = vec![0_u128; rules.goods.len()];
    for order in &orders {
        let units = u128::from(order.units);
        let value = values[order.payer];
        let limit = order.worth.saturating_sub(budgets[order.payer]);
        extra[order.good] += if value <= limit {
            units
        } else {
            mul_div_floor(units, limit, value).ok_or_else(overflow)?
        };
    }
    Ok(extra)
}
