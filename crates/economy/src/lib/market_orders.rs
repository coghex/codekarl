//! Market orders.

use super::{
    BTreeMap, BuildingState, Canonical, CanonicalError, DataError, PlaceState, PopState, Reader,
    Rules, budget, clothing, comfort_groups, contracts, culture_goods, fuel,
    live_comfort_targets_cultured, live_food_targets, live_species, market, missing_data, status,
    storehouse_physical_stock_checked, swap, tier_target_units,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
/// One pop's buy and sell orders from the latest daily price step, saved for display (CK-473 rule 25).
/// The simulation never reads these back; the noon market recomputes its own orders fresh.
pub struct PopMarketOrders {
    /// Funded buy units by good, in rules order.
    pub buy_orders: Vec<u128>,
    /// Offered sell units by good, in rules order (personal + owner parts of building sells).
    pub sell_orders: Vec<u128>,
}

impl Canonical for PopMarketOrders {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.buy_orders.encode(out)?;
        self.sell_orders.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            buy_orders: Vec::<u128>::decode(input)?,
            sell_orders: Vec::<u128>::decode(input)?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
/// Orders used by a place's latest daily price step; cached for display, never canonicalized.
pub struct DailyMarketOrders {
    /// Units bought by local pops and buildings, in rules good order.
    pub buy_units: Vec<u128>,
    /// Units offered by local pops and buildings, in rules good order.
    pub sell_units: Vec<u128>,
    /// Funded status portions from this market read, indexed by pop, building and species.
    pub status_rows: Vec<StatusOrder>,
    /// Whether each pop had room for cattle and horses at this read.
    pub status_room: Vec<[bool; 2]>,
    /// Whether each pop still needed cattle and horses at this read.
    pub status_unmet: Vec<[bool; 2]>,
}

/// A funded status herd order, kept only for the current session's display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusOrder {
    /// Owner paying for this part.
    pub pop: usize,
    /// Building that will receive the animals.
    pub building: usize,
    /// Herd species in rules order.
    pub species: usize,
    /// Whole funded heads in the status part.
    pub heads: u64,
}

/// What a pop has of a good, at home and in storehouses.
///
/// # Errors
/// Returns an error for a pop or good outside the place.
pub fn pop_market_holding(
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("market.pop".to_owned(), "pop index is outside place"))?;
    let mut holding =
        u128::from(*pop.stock.get(good_index).ok_or_else(|| {
            missing_data("market.pop.stock".to_owned(), "good dimension mismatch")
        })?);
    for building in &place.buildings {
        if let Some(accounts) = &building.storehouse_accounts {
            let account = accounts.pops.get(pop_index).ok_or_else(|| {
                missing_data(
                    format!("places.{}.storehouse.accounts", place.id),
                    "pop account dimension mismatch",
                )
            })?;
            let amount = account.get(good_index).ok_or_else(|| {
                missing_data(
                    "market.storehouse.account".to_owned(),
                    "good dimension mismatch",
                )
            })?;
            holding = holding.checked_add(u128::from(*amount)).ok_or_else(|| {
                missing_data("market.pop.holding".to_owned(), "holding sum overflow")
            })?;
        }
    }
    Ok(holding)
}

pub(super) fn building_market_holding(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    good_index: usize,
) -> Result<u128, DataError> {
    if let Some(accounts) = &building.storehouse_accounts {
        if accounts.communal.len() != rules.goods.len()
            || accounts
                .pops
                .iter()
                .any(|account| account.len() != rules.goods.len())
            || storehouse_physical_stock_checked(rules, accounts)? != building.stock
        {
            return Err(missing_data(
                format!("places.{}.storehouse", place.id),
                "storehouse physical stock differs from its accounts",
            ));
        }
        return Ok(u128::from(*accounts.communal.get(good_index).ok_or_else(
            || {
                missing_data(
                    "market.storehouse.communal".to_owned(),
                    "good dimension mismatch",
                )
            },
        )?));
    }
    Ok(u128::from(*building.stock.get(good_index).ok_or_else(
        || {
            missing_data(
                "market.building.stock".to_owned(),
                "good dimension mismatch",
            )
        },
    )?))
}

pub(super) fn live_food_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    live_food_targets(rules, place, pop_index)?
        .get(good_index)
        .copied()
        .ok_or_else(|| missing_data("market.good".into(), "unknown good"))
}

/// What a pop wishes to hold of a good: the largest of its `food` target, its comforts and, unless it is short of food, a year of
/// table salt.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn pop_target_from_food(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
    food: u128,
    short_of_food: bool,
) -> Result<u128, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("market.pop.size".into(), "population overflow"))?;
    let comfort = tier_target_units(rules, &pop.kind, people, good_index, 1)?
        .max(tier_target_units(rules, &pop.kind, people, good_index, 2)?);
    let salt = if short_of_food {
        0
    } else {
        crate::food_energy::table_salt_for_a_year(&rules.goods[good_index], people)
    };
    Ok(food.max(comfort).max(salt))
}

/// How much of a good a home wants to hold.
///
/// # Errors
/// Returns an error for an inconsistent place.
pub fn live_pop_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    let food = live_food_target_units(rules, place, pop_index, good_index)?;
    let short_of_food = crate::food_plan::short_of_food(rules, place, place, pop_index)?;
    pop_target_from_food(
        rules,
        &place.pops[pop_index],
        good_index,
        food,
        short_of_food,
    )
}

/// Cultural tastes and actual goods present at one price or exchange snapshot.
pub struct TasteSnapshot<'a> {
    /// What each culture knows and likes of the goods.
    pub cultures: &'a BTreeMap<String, Vec<culture_goods::CultureGood>>,
    /// Whether the place has each good.
    pub present: &'a [bool],
    /// The place's latitude, for the sun on its homes. None in the opening's market, which does not ask what a body lacks (CK-799).
    pub latitude_e4: Option<i32>,
}

/// What a place wants to buy and sell today, without tastes.
///
/// # Errors
/// Returns an error for an inconsistent place.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn daily_market_orders(
    rules: &Rules,
    place: &PlaceState,
) -> Result<DailyMarketOrders, DataError> {
    daily_market_orders_with_taste(rules, place, None)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn daily_market_orders_with_taste(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
) -> Result<DailyMarketOrders, DataError> {
    daily_market_orders_with_views(rules, place, place, taste, None)
}

#[cfg(any(test, feature = "test-fixtures"))]
pub(super) fn daily_market_orders_with_views(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    locks: Option<&contracts::PlaceEstateLocks>,
) -> Result<DailyMarketOrders, DataError> {
    daily_market_orders_with_pop_orders(rules, place, supply, taste, locks)
        .map(|(orders, _)| orders)
}

pub(crate) fn build_market_sell_preps(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    food: &crate::food_lots::PlaceFood,
    pop_orders: &mut [PopMarketOrders],
    sell_units: &mut [u128],
) -> Result<Vec<budget::PopOrderPrep>, DataError> {
    build_market_sell_preps_at_prices(
        rules,
        place,
        supply,
        &place.prices_milli,
        taste,
        food,
        pop_orders,
        sell_units,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Builds household sell orders and PopOrderPrep from one consistent price snapshot."
)]
pub(crate) fn build_market_sell_preps_at_prices(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    taste: Option<&TasteSnapshot<'_>>,
    food: &crate::food_lots::PlaceFood,
    pop_orders: &mut [PopMarketOrders],
    sell_units: &mut [u128],
) -> Result<Vec<budget::PopOrderPrep>, DataError> {
    let mut pop_preps = Vec::with_capacity(place.pops.len());
    for (pop, pop_order) in pop_orders.iter_mut().enumerate().take(place.pops.len()) {
        let (offers, prep) =
            household_offers_at_prices(rules, place, supply, prices, pop, taste, food)?;
        let totals = pop_order.sell_orders.iter_mut().zip(sell_units.iter_mut());
        for ((order, total), units) in totals.zip(offers) {
            for sum in [order, total] {
                *sum = sum
                    .checked_add(units)
                    .ok_or_else(|| missing_data("market.sell".to_owned(), "sell order overflow"))?;
            }
        }
        pop_preps.push(prep);
    }
    Ok(pop_preps)
}

/// What a household offers at market of its own store and account, by good, with what its orders are made from.
pub(crate) fn household_offers(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    food: &crate::food_lots::PlaceFood,
) -> Result<(Vec<u128>, budget::PopOrderPrep), DataError> {
    household_offers_at_prices(
        rules,
        place,
        supply,
        &place.prices_milli,
        pop_index,
        taste,
        food,
    )
}

fn household_offers_at_prices(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    food: &crate::food_lots::PlaceFood,
) -> Result<(Vec<u128>, budget::PopOrderPrep), DataError> {
    let goods = rules.goods.len();
    let pop = &place.pops[pop_index];
    let supply_pop = supply
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("market.supply".into(), "population missing"))?;
    let home = food.home(pop_index)?;
    let short_of_food =
        crate::food_plan::short_of_food_with(rules, place, supply, pop_index, Some(food.left()))?;
    let food_targets = home.targets.clone();
    let comfort_targets = match taste {
        Some(snapshot) => {
            let culture = snapshot
                .cultures
                .get(&pop.culture)
                .ok_or_else(|| missing_data("market.culture".into(), "culture is missing"))?;
            Some(live_comfort_targets_cultured(
                rules,
                pop,
                culture,
                snapshot.present,
                short_of_food,
            )?)
        }
        None => None,
    };
    let heat_target = fuel::fuel_year_target(rules, place, pop)?;
    let fuel_spare = fuel::fuel_spare(
        rules,
        &supply_pop.stock,
        pop.consumption.hearth_milli,
        heat_target
            .checked_add(u128::from(pop.consumption.comfort_milli))
            .ok_or_else(|| missing_data("fuel.target".to_owned(), "target overflow"))?,
        prices,
    )?;
    let groups = comfort_groups::comfort_groups(rules, pop, taste, prices)?;
    let mut member_targets = vec![0; goods];
    comfort_groups::set_member_targets(&groups, place, supply, pop_index, &mut member_targets)?;
    let mut spare = fuel_spare.clone();
    comfort_groups::cap_spare(&groups, place, pop_index, &mut spare)?;
    let mut offers = spare.into_iter().map(u128::from).collect::<Vec<_>>();
    let clothing_target = u128::from(
        clothing::daily_need(&pop.cells)
            .ok_or_else(|| missing_data("clothing.target".into(), "need overflow"))?,
    ) * 365;
    let clothing_spare = clothing::spare(
        rules,
        &supply_pop.stock,
        pop.clothing_state.balance_tenths,
        clothing_target,
        prices,
    )?;
    let mut targets = vec![0_u128; goods];
    for (good_index, good) in rules.goods.iter().enumerate() {
        if good.clothing_person_days > 0 {
            offers[good_index] = offers[good_index]
                .checked_add(u128::from(clothing_spare[good_index]))
                .ok_or_else(|| missing_data("clothing.sell".into(), "sell overflow"))?;
            continue;
        }
        if good.category_supplied("fuel", 1) > 0 {
            continue;
        }
        let holding = pop_market_holding(supply, pop_index, good_index)?;
        let target = if comfort_groups::group_of(&groups, good_index).is_some() {
            member_targets[good_index]
        } else if let Some(comfort) = &comfort_targets {
            food_targets[good_index].max(comfort[good_index])
        } else {
            pop_target_from_food(
                rules,
                pop,
                good_index,
                food_targets[good_index],
                short_of_food,
            )?
        };
        targets[good_index] = target;
        // A pop offers whatever it holds above its target, with or without a hunger value (CK-391): the
        // exchange swaps the same spare, so the price step and the exchange see the same offers.
        offers[good_index] = offers[good_index]
            .checked_add(holding.saturating_sub(target))
            .ok_or_else(|| missing_data("market.sell".to_owned(), "sell order overflow"))?;
    }
    let prep = budget::PopOrderPrep {
        short_of_food,
        food_targets,
        comfort_targets,
        member_targets,
        targets,
        targets_complete: false,
        groups,
        heat_target,
        fuel_spare,
        clothing_target,
        clothing_spare,
        mends: home.mends.clone(),
        by_class: home.known.is_some(),
    };
    Ok((offers, prep))
}

pub(super) fn daily_market_orders_with_pop_orders(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    taste: Option<&TasteSnapshot<'_>>,
    locks: Option<&contracts::PlaceEstateLocks>,
) -> Result<(DailyMarketOrders, Vec<PopMarketOrders>), DataError> {
    let goods = rules.goods.len();
    let mut orders = DailyMarketOrders {
        buy_units: vec![0; goods],
        sell_units: vec![0; goods],
        status_rows: Vec::new(),
        status_room: Vec::new(),
        status_unmet: Vec::new(),
    };
    let mut pop_orders: Vec<PopMarketOrders> = (0..place.pops.len())
        .map(|_| PopMarketOrders {
            buy_orders: vec![0; goods],
            sell_orders: vec![0; goods],
        })
        .collect();
    let empty_locks = contracts::PlaceEstateLocks::default();
    let parts = swap::BuildingParts::new_with_status(
        rules,
        place,
        supply,
        &place.prices_milli,
        0,
        locks.unwrap_or(&empty_locks),
        taste,
    )?;
    let pop_preps = build_market_sell_preps(
        rules,
        place,
        supply,
        taste,
        &parts.food,
        &mut pop_orders,
        &mut orders.sell_units,
    )?;
    let budget::OrdersWithParts {
        funded,
        building_parts,
        budgets,
        plans,
        ..
    } = budget::orders_with_views_and_parts(
        rules,
        place,
        supply,
        &place.prices_milli,
        taste,
        locks,
        Some(parts),
        Some(pop_preps),
    )?;
    (orders.status_rows, orders.status_room, orders.status_unmet) =
        status::funded_status_rows(rules, place, locks.unwrap_or(&empty_locks), &funded)?;
    finalize_market_orders(
        rules,
        place,
        supply,
        &place.prices_milli,
        locks,
        &building_parts,
        &funded,
        &budgets,
        Some(&plans),
        &mut pop_orders,
        &mut orders,
    )?;
    Ok((orders, pop_orders))
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Aggregates funded buy orders, fuel/clothing orders, live offers, building spare, and extra repair demand."
)]
pub(crate) fn finalize_market_orders(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    locks: Option<&contracts::PlaceEstateLocks>,
    building_parts: &swap::BuildingParts,
    funded: &[Vec<budget::Want>],
    budgets: &[u128],
    prebuilt_plans: Option<&[budget::PaidPlan]>,
    pop_orders: &mut [PopMarketOrders],
    orders: &mut DailyMarketOrders,
) -> Result<(), DataError> {
    let empty_locks = contracts::PlaceEstateLocks::default();
    let live = live_species(rules);
    for (pop, rows) in funded.iter().enumerate() {
        let mut heat = 0_u128;
        let mut fuel_value = 0_u128;
        let mut comfort_heat = 0_u128;
        let mut comfort_value = 0_u128;
        let mut clothing_units = 0_u128;
        let mut clothing_value = 0_u128;
        for row in rows {
            match row.destination {
                budget::Destination::Fuel => {
                    heat = heat
                        .checked_add(row.funded)
                        .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
                    fuel_value = fuel_value
                        .checked_add(row.funded_value)
                        .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
                }
                budget::Destination::ComfortFuel => {
                    comfort_heat = comfort_heat
                        .checked_add(row.funded)
                        .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
                    comfort_value = comfort_value
                        .checked_add(row.funded_value)
                        .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
                }
                budget::Destination::Clothing => {
                    clothing_units = clothing_units
                        .checked_add(row.funded)
                        .ok_or_else(|| missing_data("clothing.buy".into(), "buy overflow"))?;
                    clothing_value = clothing_value
                        .checked_add(row.funded_value)
                        .ok_or_else(|| missing_data("clothing.buy".into(), "buy overflow"))?;
                }
                budget::Destination::Household(good)
                | budget::Destination::Mend { good, .. }
                | budget::Destination::Herd { good, .. }
                | budget::Destination::BuildingInput { good, .. }
                | budget::Destination::Job { good, .. } => {
                    pop_orders[pop].buy_orders[good] = pop_orders[pop].buy_orders[good]
                        .checked_add(row.funded)
                        .ok_or_else(|| missing_data("market.buy".into(), "buy overflow"))?;
                    orders.buy_units[good] = orders.buy_units[good]
                        .checked_add(row.funded)
                        .ok_or_else(|| missing_data("market.buy".into(), "buy overflow"))?;
                }
            }
        }
        if let Some((good, loads)) =
            budget::price_fuel_order(rules, prices, budget::Destination::Fuel, heat, fuel_value)?
        {
            pop_orders[pop].buy_orders[good] = pop_orders[pop].buy_orders[good]
                .checked_add(loads)
                .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
            orders.buy_units[good] = orders.buy_units[good]
                .checked_add(loads)
                .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
        }
        if let Some((good, loads)) = budget::price_fuel_order(
            rules,
            prices,
            budget::Destination::ComfortFuel,
            comfort_heat,
            comfort_value,
        )? {
            pop_orders[pop].buy_orders[good] = pop_orders[pop].buy_orders[good]
                .checked_add(loads)
                .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
            orders.buy_units[good] = orders.buy_units[good]
                .checked_add(loads)
                .ok_or_else(|| missing_data("fuel.buy".into(), "buy overflow"))?;
        }
        if let Some((good, loads)) =
            budget::price_clothing_order(rules, prices, clothing_units, clothing_value)?
        {
            pop_orders[pop].buy_orders[good] = pop_orders[pop].buy_orders[good]
                .checked_add(loads)
                .ok_or_else(|| missing_data("clothing.buy".into(), "buy overflow"))?;
            orders.buy_units[good] = orders.buy_units[good]
                .checked_add(loads)
                .ok_or_else(|| missing_data("clothing.buy".into(), "buy overflow"))?;
        }
        for (good, species) in live.iter().enumerate() {
            if let Some(species) = *species {
                let offered = u128::from(place.trade.offered(pop, species));
                pop_orders[pop].sell_orders[good] = pop_orders[pop].sell_orders[good]
                    .checked_add(offered)
                    .ok_or_else(|| missing_data("market.sell".into(), "sell overflow"))?;
                orders.sell_units[good] = orders.sell_units[good]
                    .checked_add(offered)
                    .ok_or_else(|| missing_data("market.sell".into(), "sell overflow"))?;
            }
        }
    }
    for building in &building_parts.spare {
        for (pop, shares) in building.iter().enumerate() {
            for (good, &share) in shares.iter().enumerate() {
                pop_orders[pop].sell_orders[good] = pop_orders[pop].sell_orders[good]
                    .checked_add(share)
                    .ok_or_else(|| missing_data("market.sell".to_owned(), "sell order overflow"))?;
                orders.sell_units[good] = orders.sell_units[good]
                    .checked_add(share)
                    .ok_or_else(|| missing_data("market.sell".to_owned(), "sell order overflow"))?;
            }
        }
    }
    let extra = market::extra_demand_with_supply_and_plans(
        rules,
        place,
        Some(supply),
        locks.unwrap_or(&empty_locks),
        building_parts,
        funded,
        budgets,
        prebuilt_plans,
    )?;
    for (total, units) in orders.buy_units.iter_mut().zip(extra) {
        *total = total
            .checked_add(units)
            .ok_or_else(|| missing_data("market.buy".into(), "buy overflow"))?;
    }
    Ok(())
}
