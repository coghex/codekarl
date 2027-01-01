//! Shared noon market books, inventory movement primitives, look snapshots, and entry points.
//!
//! The noon market core itself lives in [`crate::market`] (CK-473).

use crate::animal_lots::{AnimalLot, Stand};
use crate::food_lots::{KeptAgain, PlaceFood};
use crate::{
    DataError, EconomyState, PlaceState, Rules, comfort_groups, fuel, live_species, missing_data,
    pop_market_holding, pop_target_from_food, trade,
};
use std::collections::BTreeMap;

mod exchange;
mod may_leave;
pub(crate) use may_leave::may_leave;
mod under_year;
pub(crate) use under_year::Unpaid;
mod visit;
pub(crate) use exchange::{Coming, Exchange};
pub(crate) use visit::{Visit, capacity_bound, max_fitting};
#[cfg(test)]
pub(crate) use visit::{stage_departure, take_spoken};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod turn_demand_tests;

/// With fewer days of food than this, a household bids for food only, plans trips for food only and pays for no repairs.
pub(crate) const FOOD_DAYS_KEPT: u64 = 20;

/// Every owner pop's remaining want of each building's herds below standard, `[building][pop][species]` (CK-430): fixed when the
/// exchange begins, and spent by the animals the pops receive, in the buildings' order.
pub(crate) type HerdWants = Vec<Vec<Vec<u64>>>;

/// Runs every place's noon market at its current prices with no neighbours.
///
/// # Errors
/// The first data error, leaving `state` partly changed: the caller works on a copy.
#[cfg(test)]
pub(crate) fn run_daily_swaps(rules: &Rules, state: &mut EconomyState) -> Result<(), DataError> {
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    run_daily_swaps_at_prices(rules, state, &prices)
}

#[cfg(test)]
pub(crate) fn run_daily_swaps_at_prices(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
) -> Result<(), DataError> {
    run_noon_exchange_traced(rules, state, prices, &BTreeMap::new(), 0, None, None).map(|_| ())
}

/// Runs the noon market with the given neighbour table.
#[cfg(test)]
pub(crate) fn run_neighbour_swaps_at_prices(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
) -> Result<(), DataError> {
    run_noon_exchange_traced(rules, state, prices, neighbours, 0, None, None).map(|_| ())
}

/// The noon market at every place, with expeditions arrived by 11:00 taking part at their destination.
#[cfg(test)]
pub(crate) fn run_noon_exchange(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(), DataError> {
    run_noon_exchange_with_locks(rules, state, prices, neighbours, now, None)
}

/// The same noon market using a caller-frozen place inventory view.
#[cfg(test)]
pub(crate) fn run_noon_exchange_with_locks(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
    reservations: Option<&[crate::contracts::PlaceEstateLocks]>,
) -> Result<(), DataError> {
    run_noon_exchange_traced(rules, state, prices, neighbours, now, reservations, None).map(|_| ())
}

pub(crate) fn run_noon_exchange_traced(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
    reservations: Option<&[crate::contracts::PlaceEstateLocks]>,
    day: Option<&crate::market::NoonDay<'_>>,
) -> Result<Vec<crate::daily_ledger::Segment>, DataError> {
    crate::market::run_noon_market(rules, state, prices, neighbours, now, reservations, day)
        .map(|outcome| outcome.segments)
}

/// What a pop has of a good and what it lacks, against its target (rule 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Position {
    /// The holding above the target.
    pub(crate) spare: u128,
    /// The target less the holding, above zero.
    pub(crate) want: u128,
}

/// A pop's position for a good: the holding is its store plus its storehouse account, the target the one its orders use. The exchange
/// keeps the same figures in its [`Book`]; this reads them afresh from the place.
#[cfg(test)]
pub(crate) fn pop_position(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<Position, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("swap.good".to_owned(), "good index is outside rules"))?;
    if good.category_supplied("fuel", 1) > 0 || good.clothing_person_days > 0 {
        return Ok(Book::new(rules, place, &place.prices_milli)?.position(pop_index, good_index));
    }
    let holding = pop_market_holding(place, pop_index, good_index)?;
    let targets = crate::live_food_targets(rules, place, pop_index)?;
    let target = pop_target_from_food(
        rules,
        &place.pops[pop_index],
        good_index,
        targets[good_index],
        short_of_food(rules, place, place, pop_index)?,
    )?;
    Ok(Position {
        spare: holding.saturating_sub(target),
        want: target.saturating_sub(holding),
    })
}

/// Return `Some(index)` when `weights` has exactly one positive entry, allowing zero-allocation
/// single-owner share assignment without sorting remainders.
#[inline]
pub(crate) fn single_owner_index(weights: &[u64]) -> Option<usize> {
    let mut sole = None;
    for (index, &weight) in weights.iter().enumerate() {
        if weight > 0 {
            if sole.is_some() {
                return None;
            }
            sole = Some(index);
        }
    }
    sole
}

/// `largest_remainder` for a total as wide as u128: each share is the total times its weight over the weights' sum, rounded down, and
/// the units left over go one each to the largest remainders, the earlier pop on a tie. The product is never formed whole: the total
/// is divided by the sum first, so any total and any weights that fit are shared exactly.
pub(crate) fn wide_shares(total: u128, weights: &[u64]) -> Result<Vec<u128>, &'static str> {
    if let Some(sole) = single_owner_index(weights) {
        let mut shares = vec![0; weights.len()];
        shares[sole] = total;
        return Ok(shares);
    }
    let sum = weights.iter().try_fold(0_u128, |sum, weight| {
        sum.checked_add(u128::from(*weight))
            .ok_or("weight sum overflow")
    })?;
    if sum == 0 {
        return Ok(vec![0; weights.len()]);
    }
    let (whole, rest) = (total / sum, total % sum);
    let mut shares = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    let mut assigned = 0_u128;
    for (index, weight) in weights.iter().enumerate() {
        let weight = u128::from(*weight);
        let part = rest.checked_mul(weight).ok_or("share product overflow")?;
        let share = whole * weight + part / sum;
        assigned += share;
        shares.push(share);
        remainders.push((part % sum, index));
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let left = usize::try_from(total - assigned).map_err(|_| "remainder too large")?;
    for (_, index) in remainders.into_iter().take(left) {
        shares[index] += 1;
    }
    Ok(shares)
}

/// Whether a pop of `place` has less than [`FOOD_DAYS_KEPT`] days of food: what its store and its account hold in the market's
/// `supply` view, and its opened food.
pub(crate) fn short_of_food(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
) -> Result<bool, DataError> {
    short_of_food_with(rules, place, supply, pop, None)
}

/// The same with what a stage has left of the home's `lots` in the buildings.
pub(crate) fn short_of_food_with(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    lots: Option<&crate::food_lots::FoodLots>,
) -> Result<bool, DataError> {
    let (food, line) = food_and_line(rules, place, supply, pop, lots)?;
    Ok(food < line)
}

/// The same for a pop whose day's burn is known, after subtracting already-drawn whole units (`deductions`) from the pop's food holdings.
pub(crate) fn short_of_food_at_with_deductions(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    burn: u64,
    deductions: Option<&[crate::home_goods::HomeParts]>,
) -> Result<bool, DataError> {
    Ok(
        food_held_with_deductions(rules, place, place, pop, deductions)?
            < crate::food_plan::line(rules, place, pop, (burn, FOOD_DAYS_KEPT), None, deductions)?,
    )
}

/// The kcal a pop holds, opened food included, and the [`FOOD_DAYS_KEPT`] days it has to hold.
pub(crate) fn food_and_line(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    lots: Option<&crate::food_lots::FoodLots>,
) -> Result<(u128, u128), DataError> {
    let food = food_held(rules, place, supply, pop)?;
    let burn = crate::food_energy::household_burn(rules, place, pop)
        .ok_or_else(|| missing_data("swap.food".into(), "invalid cohort"))?
        .total;
    let line = crate::food_plan::line(rules, supply, pop, (burn, FOOD_DAYS_KEPT), lots, None)?;
    Ok((food, line))
}

/// The kcal a pop holds, opened food included.
fn food_held(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
) -> Result<u128, DataError> {
    food_held_with_deductions(rules, place, supply, pop, None)
}

fn food_held_with_deductions(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    deductions: Option<&[crate::home_goods::HomeParts]>,
) -> Result<u128, DataError> {
    let overflow = || missing_data("swap.food".into(), "food total overflow");
    let opened = &place.pops[pop].consumption.pantry_kcal;
    let mut food = rules.ready_pantry(opened).map(u128::from).sum::<u128>();
    for (index, good) in rules.goods.iter().enumerate() {
        if good.kcal > 0 {
            let mut held = pop_market_holding(supply, pop, index)?;
            if let Some(drawn) = deductions.and_then(|rows| rows.get(index)) {
                let drawn = u128::from(drawn.units());
                held = held.checked_sub(drawn).ok_or_else(overflow)?;
            }
            food = held
                .checked_mul(u128::from(good.kcal))
                .and_then(|value| food.checked_add(value))
                .ok_or_else(overflow)?;
        }
    }
    Ok(food)
}

/// What every pop of the place holds and aims at for the day's exchange. Targets do not change in it; monastery follow the swaps, a
/// pop's holding being its store and its account together, which a swap moves goods into and out of but never between.
/// A built noon `Book`, its `BuildingParts`, and optional collected daily market orders.
pub(crate) type BookBuild = (
    Book,
    BuildingParts,
    Option<(crate::DailyMarketOrders, Vec<crate::PopMarketOrders>)>,
);

pub(crate) struct Book {
    fuel_round: u8,
    /// How many rows are the place's pops; the rows after them are the waiting expeditions' (CK-432).
    pub(crate) pops: usize,
    pub(crate) target: Vec<Vec<u128>>,
    /// Per-pop sale floor kept separate from `target` when `CK-834` revises a home's first food.
    pub(crate) sale_floor: Option<Vec<Vec<u128>>>,
    /// Per-pop comfort/group data kept only when the noon may order other food for the pop (CK-834, CK-874).
    pub(crate) food_contexts: Vec<Option<crate::budget::FoodPopContext>>,
    pub(crate) holding: Vec<Vec<u128>>,
    /// Whether each pop holds less than [`FOOD_DAYS_KEPT`] days of food, counted once when the exchange begins (rule 18).
    pub(crate) hungry: Vec<bool>,
    fuel: Vec<Vec<Option<Position>>>,
    /// The day's opening prices.
    pub(crate) fuel_prices: Vec<u64>,
    pub(crate) funded: Option<Vec<Vec<crate::budget::Want>>>,
    /// What each pop could set aside for its wishes, at base prices, when the day's list was made.
    pub(crate) budgets: Vec<u128>,
    /// The orders for a class whose members may each fill it, for the sharing again to split by what is on offer (CK-802).
    pub(crate) class_orders: Vec<crate::budget::ClassOrder>,
    /// Who pays for each building's inputs, and by what plan (CK-789).
    pub(crate) plans: Vec<crate::budget::PaidPlan>,
    /// What the second sharing leaves each pop for the day's looks (CK-789). Empty before it.
    pub(crate) handed_on: Vec<crate::budget::HandedOn>,
    fuel_data: Vec<(u128, u64)>,
    /// The heat of each good in an extra fire, with its base price.
    comfort_data: Vec<(u128, u64)>,
    clothing_data: Vec<(u128, u64)>,
    /// Per-pop combined fuel target heat (survival + comfort), for market pricing (CK-473 rules 8–10).
    pub(crate) fuel_target_heat: Vec<u128>,
    /// What each pop keeps of a good that is a member of a class in its comforts, in whole units, or 0 (CK-729).
    comfort_store: Vec<Vec<u128>>,
    /// The heat each pop lacks of its year's fuel, and whether it lacks any of that or of its comfort heat.
    heat_lack: Vec<(u128, bool)>,
    /// The heat each pop holds for need, and that of its year.
    need_heat: Vec<under_year::NeedHeat>,
    /// Down to what share of a year, in thousandths, a home here sells fuel to homes with less (CK-762). 0 before the noon sets it.
    fuel_bar_pm: u128,
    /// What each home keeps of heat for need until its own camp or bog gives again, in thousandths of a load. Empty before the bar is set.
    fuel_floor: Vec<u128>,
    /// What each pop holds of each fuel above that share and below its year, none of it spare. Empty if none.
    under_year: Vec<Vec<u128>>,
    /// What the budget leaves of each wish of a pop's own home, in the order of `funded`, for sales of such fuel (CK-762).
    unpaid: Vec<Vec<Unpaid>>,
    /// Per-pop annual clothing target in tenths of person-days, for market pricing.
    pub(crate) clothing_target_tenths: Vec<u128>,
    /// Whether each good is a live animal: a pop's want for one is its herds' shortfall, it holds none, and what it receives joins a
    /// herd (CK-430).
    pub(crate) live: Vec<bool>,
    /// What each pop has been paid into a building's communal stock for an animal sold from its herd, by good (CK-430): spent from
    /// the pop's want of the good, though it is no part of the pop's own holding, so one want is settled once.
    pub(crate) communal: Vec<Vec<u128>>,
    /// What each pop's waiting jobs still lack of each good, which the pop wants on top of its own target and which is spent by the
    /// goods it receives for them (r5 3.4: goods got for a job go to the job). Animals are in the pop's want of the animal.
    pub(crate) lack: Vec<Vec<u128>>,
    /// Actual held-stock movements made by this place's exchange.
    pub(crate) stock_entered: Vec<u64>,
    pub(crate) stock_left: Vec<u64>,
}

/// Parts of a receipt routed outside the resident's personal store.
#[derive(Clone, Copy, Default)]
pub(crate) struct RoutedReceipt {
    pub(crate) job: u64,
    pub(crate) building_input: u64,
}

#[derive(Clone)]
pub(crate) struct MarketStockFlow {
    pub(crate) entered: Vec<u64>,
    pub(crate) left: Vec<u64>,
}

impl MarketStockFlow {
    pub(crate) fn new(goods: usize) -> Self {
        Self {
            entered: vec![0; goods],
            left: vec![0; goods],
        }
    }
}

impl Book {
    #[cfg(test)]
    fn new(rules: &Rules, place: &PlaceState, opening: &[u64]) -> Result<Self, DataError> {
        Self::new_with(rules, place, opening, &[])
    }

    /// The day's book with a row after the pops' for each waiting expedition: what it holds to trade is its holding and what it is to
    /// bring home its want, so the shares and the sizes of a swap read it as they read a pop (T45).
    #[cfg(test)]
    fn new_with(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
    ) -> Result<Self, DataError> {
        Self::new_with_taste(rules, place, opening, visits, None)
    }

    #[cfg(test)]
    fn new_with_taste(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        Self::new_with_views(rules, place, place, opening, visits, taste, None)
    }

    #[cfg(test)]
    fn new_with_views(
        rules: &Rules,
        place: &PlaceState,
        supply: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
        taste: Option<&crate::TasteSnapshot<'_>>,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Result<Self, DataError> {
        let (book, _) = Self::new_with_views_and_parts(
            rules, place, supply, opening, visits, taste, locks, None,
        )?;
        Ok(book)
    }

    /// Builds the book, with the owners' parts of the buildings' spare goods: `building_parts` where the noon has already made
    /// them, or those of the place as it stands.
    #[expect(
        clippy::too_many_arguments,
        reason = "The physical and spendable views build one consistent market snapshot."
    )]
    pub(crate) fn new_with_views_and_parts(
        rules: &Rules,
        place: &PlaceState,
        supply: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
        taste: Option<&crate::TasteSnapshot<'_>>,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
        building_parts: Option<BuildingParts>,
    ) -> Result<(Self, BuildingParts), DataError> {
        let (book, parts, _) = Self::new_with_views_and_parts_and_orders(
            rules,
            place,
            supply,
            opening,
            visits,
            taste,
            locks,
            building_parts,
            false,
        )?;
        Ok((book, parts))
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "The physical and spendable views build one consistent market snapshot and optional daily order totals."
    )]
    pub(crate) fn new_with_views_and_parts_and_orders(
        rules: &Rules,
        place: &PlaceState,
        supply: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
        taste: Option<&crate::TasteSnapshot<'_>>,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
        building_parts: Option<BuildingParts>,
        collect_orders: bool,
    ) -> Result<BookBuild, DataError> {
        let rows = place.pops.len() + visits.len();
        let empty_locks = crate::contracts::PlaceEstateLocks::default();
        let parts_locks = locks.unwrap_or(&empty_locks);
        let building_parts = match building_parts {
            Some(parts) => parts,
            None => BuildingParts::new_for_exchange(
                rules,
                place,
                supply,
                opening,
                0,
                parts_locks,
                taste,
            )?,
        };
        let (mut collected_orders, precomputed_pops) = if collect_orders {
            let goods = rules.goods.len();
            let mut orders = crate::DailyMarketOrders {
                buy_units: vec![0; goods],
                sell_units: vec![0; goods],
                status_rows: Vec::new(),
                status_room: Vec::new(),
                status_unmet: Vec::new(),
            };
            let mut pop_orders: Vec<crate::PopMarketOrders> = (0..place.pops.len())
                .map(|_| crate::PopMarketOrders {
                    buy_orders: vec![0; goods],
                    sell_orders: vec![0; goods],
                })
                .collect();
            let preps = crate::build_market_sell_preps_at_prices(
                rules,
                place,
                supply,
                opening,
                taste,
                &building_parts.food,
                &mut pop_orders,
                &mut orders.sell_units,
            )?;
            (Some((orders, pop_orders)), Some(preps))
        } else {
            (None, None)
        };
        let crate::budget::OrdersWithParts {
            funded,
            pop_preps,
            herds: wants,
            building_parts,
            budgets,
            class_orders,
            plans,
            ..
        } = crate::budget::orders_with_views_and_parts(
            rules,
            place,
            supply,
            opening,
            taste,
            locks,
            Some(building_parts),
            precomputed_pops,
        )?;
        if let Some((ref mut orders, ref mut pop_orders)) = collected_orders {
            crate::finalize_market_orders(
                rules,
                place,
                supply,
                opening,
                locks,
                &building_parts,
                &funded,
                &budgets,
                Some(&plans),
                pop_orders,
                orders,
            )?;
        }
        let mut book = Self {
            fuel_round: 0,
            pops: place.pops.len(),
            target: Vec::with_capacity(rows),
            sale_floor: None,
            food_contexts: Vec::with_capacity(place.pops.len()),
            holding: Vec::with_capacity(rows),
            hungry: Vec::with_capacity(rows),
            fuel: Vec::new(),
            fuel_prices: opening.to_vec(),
            funded: Some(funded),
            budgets,
            class_orders,
            plans,
            handed_on: Vec::new(),
            fuel_data: rules
                .goods
                .iter()
                .enumerate()
                .map(|(i, g)| (rules.fuel_supply(i), g.base_price))
                .collect(),
            comfort_data: rules
                .goods
                .iter()
                .map(|g| (fuel::comfort_heat(g, 1), g.base_price))
                .collect(),
            clothing_data: rules
                .goods
                .iter()
                .map(|g| (u128::from(g.clothing_person_days) * 10, g.base_price))
                .collect(),
            fuel_target_heat: Vec::with_capacity(place.pops.len()),
            clothing_target_tenths: Vec::with_capacity(place.pops.len()),
            comfort_store: Vec::with_capacity(place.pops.len()),
            heat_lack: vec![(0, false); place.pops.len()],
            need_heat: vec![under_year::NeedHeat::default(); place.pops.len()],
            fuel_bar_pm: 0,
            fuel_floor: Vec::new(),
            under_year: vec![Vec::new(); place.pops.len()],
            unpaid: Vec::new(),
            live: live_species(rules).iter().map(Option::is_some).collect(),
            communal: vec![vec![0; rules.goods.len()]; rows],
            lack: vec![vec![0; rules.goods.len()]; rows],
            stock_entered: vec![0; rules.goods.len()],
            stock_left: vec![0; rules.goods.len()],
        };
        let live = live_species(rules);
        let (job_goods, job_animals) = trade::lacks(rules, place);
        for (pop_index, (pop, prep)) in place.pops.iter().zip(pop_preps).enumerate() {
            let hungry = prep.short_of_food;
            let groups = prep.groups;
            let food_context = if prep.mends.is_empty() && !prep.by_class {
                None
            } else {
                let comfort = |good| pop_target_from_food(rules, pop, good, 0, hungry);
                Some(crate::budget::FoodPopContext {
                    comfort_targets: match prep.comfort_targets {
                        Some(targets) => targets,
                        None => (0..rules.goods.len())
                            .map(comfort)
                            .collect::<Result<_, _>>()?,
                    },
                    group_members: (0..rules.goods.len())
                        .map(|g| comfort_groups::group_of(&groups, g).is_some())
                        .collect(),
                })
            };
            book.food_contexts.push(food_context);
            let mut store = vec![0; rules.goods.len()];
            for group in &groups {
                for &(good, _) in &group.members {
                    store[good] = group.store_units(good).unwrap_or(0);
                }
            }
            book.comfort_store.push(store);
            let mut target = Vec::with_capacity(rules.goods.len());
            let mut holding = Vec::with_capacity(rules.goods.len());
            for (good_index, &live_species) in live.iter().enumerate() {
                let held = pop_market_holding(supply, pop_index, good_index)?;
                if rules.fuel_supply(good_index) > 0 {
                    target.push(if comfort_groups::group_of(&groups, good_index).is_some() {
                        prep.targets[good_index]
                    } else {
                        0
                    });
                    holding.push(held);
                } else if comfort_groups::group_of(&groups, good_index).is_some() {
                    target.push(prep.targets[good_index]);
                    holding.push(held);
                } else if let Some(species) = live_species {
                    // The want is what the pop's herds lack of their standard levels and its jobs lack of the animal; the pop holds
                    // no animal itself but the ones its given-up jobs have on offer (11b.1).
                    target.push(
                        wants
                            .iter()
                            .map(|building| u128::from(building[pop_index][species]))
                            .sum::<u128>()
                            + u128::from(job_animals[pop_index][species]),
                    );
                    holding.push(u128::from(place.trade.offered(pop_index, species)));
                } else {
                    target.push(prep.targets[good_index]);
                    holding.push(held);
                }
            }
            book.lack[pop_index] = job_goods[pop_index]
                .iter()
                .map(|lack| u128::from(*lack))
                .collect();
            book.hungry.push(hungry);
            book.target.push(target);
            book.holding.push(holding);
            book.fuel_target_heat
                .push(crate::market::pop_fuel_target_heat(rules, place, pop)?);
            book.clothing_target_tenths.push(prep.clothing_target);
        }
        for visit in visits {
            book.target.push(
                visit
                    .expedition
                    .plan
                    .wanted
                    .iter()
                    .map(|units| u128::from(*units))
                    .collect(),
            );
            book.holding
                .push(visit.cargo.iter().map(|units| u128::from(*units)).collect());
            book.hungry.push(false);
        }
        book.fuel = vec![vec![None; rules.goods.len()]; rows];
        for pop in 0..place.pops.len() {
            book.refresh_fuel(rules, place, pop, locks)?;
        }
        Ok((book, building_parts, collected_orders))
    }

    /// Opening prices that this book's plans and fuel targets were built with.
    pub(crate) fn opening_prices(&self) -> &[u64] {
        &self.fuel_prices
    }

    pub(crate) fn refresh_fuel(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        pop_index: usize,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Result<(), DataError> {
        let pop = &place.pops[pop_index];
        let available = unlocked_stock(place, pop_index, locks)?;
        let stock = available.as_deref().unwrap_or(&pop.stock);
        let target = fuel::fuel_year_target(rules, place, pop)?;
        let holding = fuel::fuel_holding(rules, stock, pop.consumption.hearth_milli)?;
        let spare = fuel::fuel_spare(
            rules,
            stock,
            pop.consumption.hearth_milli,
            target
                .checked_add(u128::from(pop.consumption.comfort_milli))
                .ok_or_else(|| missing_data("fuel.target".to_owned(), "target overflow"))?,
            &self.fuel_prices,
        )?;
        // The pop has one fuel shortfall, which each fuel states as a load count. The heat it was paid into a seller's building for an
        // animal (CK-430) spends that shortfall, whichever fuel it was paid in; it is no part of the pop's own holding.
        let mut paid_heat = 0_u128;
        let _ = rules.for_each_fuel_member::<()>(|i, supply| {
            paid_heat += self.communal[pop_index][i] * supply;
            Ok(())
        });
        let held_for_need = holding.saturating_sub(u128::from(pop.consumption.comfort_milli));
        self.need_heat[pop_index] = under_year::NeedHeat {
            held: held_for_need,
            year: target,
        };
        let short = target
            .saturating_sub(held_for_need)
            .saturating_sub(paid_heat);
        let whole_target = self.fuel_target_heat[pop_index];
        self.heat_lack[pop_index] = (short, holding.saturating_add(paid_heat) < whole_target);
        self.fuel[pop_index] = (0..rules.goods.len())
            .map(|i| {
                let supply = rules.fuel_supply(i);
                if supply == 0 {
                    return Ok(None);
                }
                let mut position = Position {
                    spare: u128::from(spare[i]),
                    want: short.div_ceil(supply),
                };
                if self.comfort_store[pop_index][i] > 0 {
                    // It is a comfort too: only what is beyond the store is spare, and the store's lack is wanted beside the heat's.
                    let held = comfort_held(place, pop_index, i, stock, locks)?;
                    let target = self.target[pop_index][i];
                    position.spare = position.spare.min(held.saturating_sub(target));
                    position.want += target.saturating_sub(held);
                }
                Ok(Some(position))
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let clothing_target = u128::from(
            crate::clothing::daily_need(&pop.cells)
                .ok_or_else(|| missing_data("clothing.target".into(), "need overflow"))?,
        ) * 365;
        let clothing_holding =
            crate::clothing::holding(rules, stock, pop.clothing_state.balance_tenths)?;
        let clothing_spare = crate::clothing::spare(
            rules,
            stock,
            pop.clothing_state.balance_tenths,
            clothing_target,
            &self.fuel_prices,
        )?;
        for (i, good) in rules.goods.iter().enumerate() {
            if good.clothing_person_days > 0 {
                let supply = u128::from(good.clothing_person_days) * 10;
                self.fuel[pop_index][i] = Some(Position {
                    spare: u128::from(clothing_spare[i]),
                    want: clothing_target
                        .saturating_sub(clothing_holding)
                        .div_ceil(supply),
                });
            }
        }
        self.refresh_under_year(rules, place, pop_index, stock, locks)
    }

    /// The target a pop's own price of a good is reckoned with: its heat target in loads of a fuel, its clothing target in pieces of a
    /// clothing good, and its target of any other. A fuel wanted for a comfort alone, no heat lacking, has the comfort's (CK-729).
    pub(crate) fn price_target(&self, rules: &Rules, pop: usize, good: usize) -> u128 {
        let item = &rules.goods[good];
        let fuel_supply = self.fuel_data[good].0;
        let store = self.comfort_store[pop][good];
        if fuel_supply > 0 {
            let wanted = self.fuel[pop][good].is_some_and(|position| position.want > 0);
            if store > 0 && wanted && !self.heat_lack[pop].1 {
                store
            } else {
                self.fuel_target_heat[pop].div_ceil(fuel_supply)
            }
        } else if item.clothing_person_days > 0 {
            self.clothing_target_tenths[pop].div_ceil(u128::from(item.clothing_person_days) * 10)
        } else if store > 0 {
            store
        } else {
            self.target[pop][good]
        }
    }

    pub(crate) fn raw_position(&self, pop: usize, good: usize) -> Position {
        let lack = self.lack[pop][good];
        if let Some(position) = self.fuel[pop][good] {
            Position {
                spare: position.spare,
                want: position.want + lack,
            }
        } else {
            let paid = self.communal[pop][good];
            let (target, holding) = (self.target[pop][good], self.holding[pop][good]);
            let floor = self
                .sale_floor
                .as_ref()
                .and_then(|floors| floors.get(pop))
                .map_or(target, |floors| floors[good].max(target));
            Position {
                spare: holding.saturating_sub(floor),
                want: target.saturating_sub(holding).saturating_sub(paid) + lack,
            }
        }
    }

    pub(crate) fn position(&self, pop: usize, good: usize) -> Position {
        let old = self.raw_position(pop, good);
        let Some(rows) = self.funded.as_ref().and_then(|rows| rows.get(pop)) else {
            return old;
        };
        Position {
            spare: old.spare,
            want: self.want_in(rows, good),
        }
    }

    /// The units of a good that these wishes pay for.
    fn want_in(&self, rows: &[crate::budget::Want], good: usize) -> u128 {
        let mut classes = FundedClasses::default();
        let mut want = 0_u128;
        for row in rows {
            if classes.add(row, self.fuel_round) == Some(good) {
                want = want.saturating_add(row.funded);
            }
        }
        self.with_class_wants(good, want, &classes)
    }

    /// Derives the resident's wants for one posting/bidding turn.
    /// The caller provides scratch for all goods and refreshes it every turn.
    pub(crate) fn fill_turn_wants(&self, pop: usize, wants: &mut [u128]) {
        let mut tiers = vec![None; wants.len()];
        self.fill_turn_wants_and_tiers(pop, wants, &mut tiers);
    }

    /// Derives both the resident's wants and lowest active funded tier for every good in one pass.
    pub(crate) fn fill_turn_wants_and_tiers(
        &self,
        pop: usize,
        wants: &mut [u128],
        tiers: &mut [Option<usize>],
    ) {
        use crate::budget::Destination;
        let Some(rows) = self.funded.as_ref().and_then(|rows| rows.get(pop)) else {
            for (good, want) in wants.iter_mut().enumerate() {
                *want = self.raw_position(pop, good).want;
                tiers[good] = None;
            }
            return;
        };
        wants.fill(0);
        tiers.fill(None);
        let mut classes = FundedClasses::default();
        // Lowest active funded tier ignores `fuel_round`, matching `GroupMarket::lowest_funded_tier`.
        let mut surv_h = 0_u128;
        let mut surv_v = 0_u128;
        let mut surv_tier: Option<usize> = None;
        let mut comf_h = 0_u128;
        let mut comf_v = 0_u128;
        let mut comf_tier: Option<usize> = None;
        let mut cloth_u = 0_u128;
        let mut cloth_v = 0_u128;
        let mut cloth_tier: Option<usize> = None;
        for row in rows {
            if let Some(good) = classes.add(row, self.fuel_round)
                && let Some(want) = wants.get_mut(good)
            {
                *want = want.saturating_add(row.funded);
            }
            if row.funded == 0 {
                continue;
            }
            match row.destination {
                Destination::Fuel => {
                    surv_h = surv_h.saturating_add(row.funded);
                    surv_v = surv_v.saturating_add(row.funded_value);
                    surv_tier = Some(surv_tier.map_or(row.tier, |t| t.min(row.tier)));
                }
                Destination::ComfortFuel => {
                    comf_h = comf_h.saturating_add(row.funded);
                    comf_v = comf_v.saturating_add(row.funded_value);
                    comf_tier = Some(comf_tier.map_or(row.tier, |t| t.min(row.tier)));
                }
                Destination::Clothing => {
                    cloth_u = cloth_u.saturating_add(row.funded);
                    cloth_v = cloth_v.saturating_add(row.funded_value);
                    cloth_tier = Some(cloth_tier.map_or(row.tier, |t| t.min(row.tier)));
                }
                Destination::Household(g)
                | Destination::Mend { good: g, .. }
                | Destination::Herd { good: g, .. }
                | Destination::BuildingInput { good: g, .. }
                | Destination::Job { good: g, .. } => {
                    if let Some(slot) = tiers.get_mut(g) {
                        *slot = Some(slot.map_or(row.tier, |t| t.min(row.tier)));
                    }
                }
            }
        }
        for (good, (want, tier)) in wants.iter_mut().zip(tiers.iter_mut()).enumerate() {
            *want = self.with_class_wants(good, *want, &classes);
            let fuel = self.fuel_data[good];
            if fuel.0 > 0
                && let Some(t) = surv_tier
                && crate::budget::fuel_loads(surv_h, surv_v, fuel.0, fuel.1) > 0
            {
                *tier = Some(tier.map_or(t, |cur| cur.min(t)));
            }
            let comfort = self.comfort_data[good];
            if comfort.0 > 0
                && let Some(t) = comf_tier
                && crate::budget::fuel_loads(comf_h, comf_v, comfort.0, comfort.1) > 0
            {
                *tier = Some(tier.map_or(t, |cur| cur.min(t)));
            }
            let clothing = self.clothing_data.get(good).copied().unwrap_or((0, 0));
            if clothing.0 > 0
                && let Some(t) = cloth_tier
                && crate::budget::fuel_loads(cloth_u, cloth_v, clothing.0, clothing.1) > 0
            {
                *tier = Some(tier.map_or(t, |cur| cur.min(t)));
            }
        }
    }

    fn with_class_wants(&self, good: usize, direct: u128, classes: &FundedClasses) -> u128 {
        let fuel = self.fuel_data[good];
        let clothing = self.clothing_data.get(good).copied().unwrap_or((0, 0));
        direct
            .saturating_add(classes.survival.loads(fuel))
            .saturating_add(classes.comfort.loads(self.comfort_data[good]))
            .saturating_add(classes.clothing.loads(clothing))
    }

    /// Removes routed job and building inputs from the credited personal holding; jobs also lack that much less.
    pub(crate) fn deliver(&mut self, pop: usize, good: usize, routed: RoutedReceipt) {
        if routed.job == 0 && routed.building_input == 0 {
            return;
        }
        self.lack[pop][good] -= u128::from(routed.job);
        if self.fuel[pop][good].is_none() {
            self.holding[pop][good] -= u128::from(routed.job) + u128::from(routed.building_input);
        }
    }
}

/// A pop's own store without what estate locks hold of it, or none if there are no locks.
fn unlocked_stock(
    place: &PlaceState,
    pop: usize,
    locks: Option<&crate::contracts::PlaceEstateLocks>,
) -> Result<Option<Vec<u64>>, DataError> {
    let Some(locks) = locks.filter(|locks| !locks.is_empty()) else {
        return Ok(None);
    };
    let stock = place.pops[pop].stock.iter().enumerate();
    stock
        .map(|(good, &amount)| {
            locks
                .personal_available(pop, good, amount)
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// What a pop holds of a good in its unlocked `stock` and in its own storehouse account.
fn comfort_held(
    place: &PlaceState,
    pop: usize,
    good: usize,
    stock: &[u64],
    locks: Option<&crate::contracts::PlaceEstateLocks>,
) -> Result<u128, DataError> {
    let account = pop_market_holding(place, pop, good)?
        - u128::from(place.pops[pop].stock[good])
        - account_locked(place, pop, good, locks);
    Ok(u128::from(stock[good]) + account)
}

/// What estate locks hold of a good in a pop's own storehouse account.
fn account_locked(
    place: &PlaceState,
    pop: usize,
    good: usize,
    locks: Option<&crate::contracts::PlaceEstateLocks>,
) -> u128 {
    let Some(locks) = locks else { return 0 };
    place
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(index, building)| {
            let held = *building
                .storehouse_accounts
                .as_ref()?
                .pops
                .get(pop)?
                .get(good)?;
            Some(u128::from(
                held - locks.account_available(index, pop, good, held)?,
            ))
        })
        .sum()
}

#[derive(Default)]
struct FundedAmount {
    units: u128,
    value: u128,
}

impl FundedAmount {
    fn add(&mut self, row: &crate::budget::Want) {
        self.units = self.units.saturating_add(row.funded);
        self.value = self.value.saturating_add(row.funded_value);
    }

    fn loads(&self, (supply, base): (u128, u64)) -> u128 {
        crate::budget::fuel_loads(self.units, self.value, supply, base)
    }
}

#[derive(Default)]
struct FundedClasses {
    survival: FundedAmount,
    comfort: FundedAmount,
    clothing: FundedAmount,
}

impl FundedClasses {
    /// Accumulates class funding and returns the destination of a direct want.
    fn add(&mut self, row: &crate::budget::Want, fuel_round: u8) -> Option<usize> {
        use crate::budget::Destination;
        match row.destination {
            Destination::Fuel if fuel_round != 2 => self.survival.add(row),
            Destination::ComfortFuel if fuel_round != 1 => self.comfort.add(row),
            Destination::Clothing => self.clothing.add(row),
            Destination::Household(g)
            | Destination::Mend { good: g, .. }
            | Destination::Herd { good: g, .. }
            | Destination::BuildingInput { good: g, .. }
            | Destination::Job { good: g, .. } => return Some(g),
            _ => {}
        }
        None
    }
}

/// Building shares are fixed at the start of the exchange and only decrease.
pub(crate) struct BuildingParts {
    pub(crate) spare: Vec<Vec<Vec<u128>>>,
    /// What the owners' workshops keep for one another. It is out of `spare` and comes off the receiving workshop's order.
    pub(crate) cover: crate::own_workshops::Cover,
    /// The units of grain that must be milled which they keep so, by building, household and good. They stay when the homes keep more or less.
    claimed: BTreeMap<(usize, usize, usize), u128>,
    /// The homes' food that the parts of food above are the rest of. Their orders and their own offers go by it too (CK-810).
    pub(crate) food: PlaceFood,
    /// Additional good IDs given a first helping when second sharing revised a home's mends (`CK-834` §4).
    pub(crate) revised_mends: Vec<Vec<usize>>,
}

impl BuildingParts {
    /// The buildings' shares with `visitors` rows after the pops' that hold none.
    #[cfg(test)]
    pub(super) fn new_with(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: usize,
    ) -> Result<Self, DataError> {
        Self::new_with_status(
            rules,
            place,
            place,
            opening,
            visitors,
            &crate::contracts::PlaceEstateLocks::default(),
            None,
        )
    }

    /// What each household can offer from its buildings, less what its workshops keep for one another (CK-712).
    pub(super) fn new_with_status(
        rules: &Rules,
        physical: &PlaceState,
        place: &PlaceState,
        opening: &[u64],
        visitors: usize,
        locks: &crate::contracts::PlaceEstateLocks,
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        let food = PlaceFood::now(rules, place, opening, taste)?;
        Self::finish_status(rules, physical, place, opening, visitors, locks, food)
    }

    /// Like [`Self::new_with_status`], retaining `HomeMendPlan` for live exchange second sharing (`CK-834`).
    pub(super) fn new_for_exchange(
        rules: &Rules,
        physical: &PlaceState,
        place: &PlaceState,
        opening: &[u64],
        visitors: usize,
        locks: &crate::contracts::PlaceEstateLocks,
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        let food = PlaceFood::now_for_exchange(rules, place, opening, taste)?;
        Self::finish_status(rules, physical, place, opening, visitors, locks, food)
    }

    fn finish_status(
        rules: &Rules,
        physical: &PlaceState,
        place: &PlaceState,
        opening: &[u64],
        visitors: usize,
        locks: &crate::contracts::PlaceEstateLocks,
        food: PlaceFood,
    ) -> Result<Self, DataError> {
        let mut parts = Self::whole(rules, physical, place, opening, visitors, locks, food)?;
        let claims = crate::own_workshops::Claims::standing(
            rules,
            physical,
            place,
            opening,
            |building, good| parts.has(building, good),
        )?;
        parts.keep_for(rules, &claims);
        Ok(parts)
    }

    /// Takes what the workshops keep for one another out of the parts.
    pub(crate) fn keep_for(&mut self, rules: &Rules, claims: &crate::own_workshops::Claims) {
        let goods = 0..rules.goods.len();
        let grains: Vec<_> = goods
            .filter(|&good| rules.goods[good].is_unmilled())
            .collect();
        let of = |spare: &[Vec<Vec<u128>>]| {
            let mut found = BTreeMap::new();
            for (building, rows) in spare.iter().enumerate() {
                for (pop, row) in rows.iter().enumerate() {
                    let units = grains
                        .iter()
                        .map(|&good| ((building, pop, good), row[good]));
                    found.extend(units.filter(|row| row.1 > 0));
                }
            }
            found
        };
        self.claimed = of(&self.spare);
        self.cover = claims.keep(&mut self.spare);
        let left = of(&self.spare);
        for (at, units) in &mut self.claimed {
            *units -= left.get(at).copied().unwrap_or(0);
        }
    }

    /// Books food that these `homes` of the place have given or got, once all of it has moved. `out` is what has left the buildings, by
    /// building, household and good.
    ///
    /// It comes off the lots, and where grain must be milled the homes and all who own a stock with them keep their grain by what they have
    /// now, in their targets and their parts too. Nothing else changes lots or keeps before the next division, so no reader can have an old
    /// one. Returns the homes that were reckoned again and what has changed for them.
    pub(crate) fn food_moved(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
        homes: &[usize],
        out: &[(usize, usize, usize, u64)],
    ) -> Result<KeptAgain, DataError> {
        let kept = self.food.moved(rules, place, locks, homes, out)?;
        for &pop in &kept.homes {
            for (building, rows) in self.spare.iter_mut().enumerate() {
                for (good, item) in rules.goods.iter().enumerate() {
                    if item.is_unmilled() {
                        let claimed = self.claimed.get(&(building, pop, good));
                        rows[pop][good] = u128::from(self.food.spare(building, pop, good))
                            .saturating_sub(claimed.copied().unwrap_or(0));
                    }
                }
            }
        }
        Ok(kept)
    }

    pub(crate) fn has(&self, building: usize, good: usize) -> bool {
        self.spare[building].iter().any(|row| row[good] > 0)
    }

    /// Each household's part of all the buildings can spare. Own supply divides it before anything is kept.
    pub(crate) fn whole(
        rules: &Rules,
        physical: &PlaceState,
        place: &PlaceState,
        opening: &[u64],
        visitors: usize,
        locks: &crate::contracts::PlaceEstateLocks,
        food: PlaceFood,
    ) -> Result<Self, DataError> {
        let sells =
            crate::building_market_sells_with_status(rules, physical, place, opening, locks)?;
        let mut spare = vec![
            vec![vec![0; rules.goods.len()]; place.pops.len() + visitors];
            place.buildings.len()
        ];
        let mut owners_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        for b in 0..place.buildings.len() {
            let weights =
                crate::ownership_shares::owner_shares_readonly_cached(place, b, &mut owners_memo)?;
            let sole_owner = single_owner_index(weights);
            for good in 0..rules.goods.len() {
                let offer = sells[b][good];
                if offer == 0 {
                    continue;
                }
                if let Some(pop) = sole_owner {
                    spare[b][pop][good] = offer;
                    continue;
                }
                let shares =
                    crate::stored_feed::parts_of(&place.buildings[b], good, offer, weights)
                        .map_err(|e| missing_data("swap.parts".to_owned(), e))?;
                for pop in 0..place.pops.len() {
                    spare[b][pop][good] = shares[pop];
                }
            }
        }
        let mut parts = Self {
            spare,
            cover: crate::own_workshops::Cover::new(),
            claimed: BTreeMap::new(),
            food,
            revised_mends: vec![Vec::new(); place.pops.len()],
        };
        parts.set_food(rules);
        Ok(parts)
    }

    /// Goods given a first helping on either the opening or revised `CK-799` list for `pop` (`CK-834` §4).
    pub(crate) fn first_food_mends(
        &self,
        pop: usize,
        goods: usize,
    ) -> Result<Vec<bool>, DataError> {
        let mut excluded = vec![false; goods];
        for mend in &self.food.home(pop)?.mends {
            if let Some(flag) = excluded.get_mut(mend.good) {
                *flag = true;
            }
        }
        if let Some(extra) = self.revised_mends.get(pop) {
            for &good in extra {
                if let Some(flag) = excluded.get_mut(good) {
                    *flag = true;
                }
            }
        }
        Ok(excluded)
    }

    /// What a home keeps in its own store and accounts of a grain that must be milled first (CK-894).
    pub(crate) fn kept_grain(&self, pop: usize, good: usize) -> Result<u128, DataError> {
        Ok(self.food.home(pop)?.grain.of(good, true).into())
    }

    /// Sets what each owner can part with of the food in the buildings by another reading of the homes.
    pub(crate) fn read_food(&mut self, rules: &Rules, food: PlaceFood) {
        self.food = food;
        self.set_food(rules);
    }

    fn set_food(&mut self, rules: &Rules) {
        let foods = rules.market_foods();
        for &good in foods.iter() {
            for (building, rows) in self.spare.iter_mut().enumerate() {
                for (pop, row) in rows.iter_mut().enumerate().take(self.food.homes()) {
                    row[good] = u128::from(self.food.spare(building, pop, good));
                }
            }
        }
    }

    fn total(&self, book: &Book, pop: usize, good: usize) -> u128 {
        self.spare
            .iter()
            .fold(book.position(pop, good).spare, |sum, b| {
                sum.saturating_add(b[pop][good])
            })
    }
}

/// What a place's pops want of each good and what they can offer of it today, in rules order, as the exchange counts them (positions
/// against targets, the buildings' shares of spare stock included in what can be offered): where a trader may sell and where it may buy.
#[cfg(test)]
pub(crate) fn place_totals(
    rules: &Rules,
    place: &PlaceState,
) -> Result<(Vec<u128>, Vec<u128>), DataError> {
    place_totals_with_taste(rules, place, None)
}

#[cfg(test)]
pub(crate) fn place_totals_with_taste(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<(Vec<u128>, Vec<u128>), DataError> {
    place_totals_with_locks(
        rules,
        place,
        taste,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

/// One household's side of its market at the hour of a look, by good in rules order (CK-716).
#[derive(Clone)]
pub(crate) struct HouseholdMarket {
    /// What it wants to buy.
    pub(crate) want: Vec<u128>,
    /// What the market lets it sell: its spare, its share of its buildings' included, less its own want of the good.
    pub(crate) surplus: Vec<u128>,
}

/// Cached resident-only (`visitors = 0`) market snapshot for one place within a look pass (CK-532).
/// Never passed to live exchanges with visiting traders (which construct `BuildingParts` with
/// `visits.len()` visitor rows).
pub(crate) struct PlaceMarketSnapshot {
    book: Book,
    parts: BuildingParts,
    want: Vec<u128>,
    spare: Vec<u128>,
    households: Vec<HouseholdMarket>,
    /// The latitude that the homes' orders were made with.
    pub(crate) latitude_e4: Option<i32>,
}

impl PlaceMarketSnapshot {
    pub(crate) fn new(
        rules: &Rules,
        place: &PlaceState,
        taste: Option<&crate::TasteSnapshot<'_>>,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        Self::new_with_supply_view(rules, place, taste, locks).map(|(snapshot, _)| snapshot)
    }

    pub(crate) fn new_with_supply_view(
        rules: &Rules,
        place: &PlaceState,
        taste: Option<&crate::TasteSnapshot<'_>>,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<(Self, Option<PlaceState>), DataError> {
        let view = if locks.is_empty() {
            None
        } else {
            Some(
                locks
                    .supply_view(place, rules)
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?,
            )
        };
        let supply = view.as_ref().unwrap_or(place);
        let parts = BuildingParts::new_with_status(
            rules,
            place,
            supply,
            &place.prices_milli,
            0,
            locks,
            taste,
        )?;
        let (book, parts) = Book::new_with_views_and_parts(
            rules,
            place,
            supply,
            &place.prices_milli,
            &[],
            taste,
            Some(locks),
            Some(parts),
        )?;
        let goods = rules.goods.len();
        let (mut want, mut spare) = (vec![0_u128; goods], vec![0_u128; goods]);
        let mut households = Vec::with_capacity(place.pops.len());
        for pop in 0..place.pops.len() {
            let mut household = HouseholdMarket {
                want: vec![0; goods],
                surplus: vec![0; goods],
            };
            for good in 0..goods {
                let wanted = book.position(pop, good).want;
                let offered = parts.total(&book, pop, good);
                want[good] = want[good].saturating_add(wanted);
                spare[good] = spare[good].saturating_add(offered);
                household.want[good] = wanted;
                household.surplus[good] = offered.saturating_sub(wanted);
            }
            households.push(household);
        }
        Ok((
            Self {
                book,
                parts,
                want,
                spare,
                households,
                latitude_e4: taste.and_then(|taste| taste.latitude_e4),
            },
            view,
        ))
    }

    /// Each home's food and what it can part with in the buildings.
    pub(crate) fn food(&self) -> &PlaceFood {
        &self.parts.food
    }

    /// Each household's side of the market, in the order of the pops.
    pub(crate) fn households(&self) -> &[HouseholdMarket] {
        &self.households
    }

    pub(crate) fn place_totals(&self) -> (&[u128], &[u128]) {
        (&self.want, &self.spare)
    }

    pub(crate) fn funded_orders(&self) -> &crate::budget::FundedOrders {
        self.book
            .funded
            .as_ref()
            .expect("PlaceMarketSnapshot always builds funded orders")
    }

    pub(crate) fn trader_view(&self, rules: &Rules, place: &PlaceState, pop: usize) -> TraderView {
        let goods = rules.goods.len();
        let (mut deficit, mut target, mut spare) = (
            vec![0_u128; goods],
            vec![0_u128; goods],
            vec![0_u128; goods],
        );
        let live = live_species(rules);
        let (_, job_animals) = trade::lacks(rules, place);
        let heat_lacking = self.book.heat_lack[pop].0 > 0;
        for good in 0..goods {
            let waiting_draught =
                live[good].map_or(0, |species| u128::from(job_animals[pop][species]));
            let position = self.book.raw_position(pop, good);
            deficit[good] = position
                .want
                .saturating_sub(self.book.lack[pop][good])
                .saturating_sub(waiting_draught);
            let store = self.book.comfort_store[pop][good];
            target[good] = if self.book.fuel_data[good].0 > 0 && heat_lacking {
                0
            } else if store > 0 {
                store
            } else {
                self.book.target[pop][good].saturating_sub(waiting_draught)
            };
            spare[good] = self.parts.total(&self.book, pop, good);
        }
        let mut spare_animals = vec![Vec::new(); rules.herd_species.len()];
        for (good, species) in live.iter().enumerate() {
            let Some(species) = *species else { continue };
            let own = self.book.position(pop, good).spare;
            let lots = &mut spare_animals[species];
            *lots = crate::animal_lots::of_given_up_jobs(place, (pop, species), own);
            for (index, (parts, building)) in
                self.parts.spare.iter().zip(&place.buildings).enumerate()
            {
                let heads = u64::try_from(parts[pop][good]).unwrap_or(u64::MAX);
                if heads > 0 {
                    lots.push(AnimalLot {
                        from: Stand::Building(index),
                        points: building.recipe_state.conditions.points(species),
                        heads,
                    });
                }
            }
        }
        TraderView {
            deficit,
            target,
            price_target: (0..goods)
                .map(|good| self.book.price_target(rules, pop, good))
                .collect(),
            spare,
            spare_animals,
            heat_lacking,
            hungry: self.book.hungry[pop],
        }
    }

    pub(crate) fn market_claims_of_others(&self, goods: usize, pop: usize) -> Vec<u128> {
        let mut claims = vec![0_u128; goods];
        for other in (0..self.book.pops).filter(|other| *other != pop) {
            for (good, claim) in claims.iter_mut().enumerate() {
                *claim = claim.saturating_add(self.book.position(other, good).want);
            }
        }
        claims
    }
}

#[cfg(test)]
pub(crate) fn place_totals_with_locks(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(Vec<u128>, Vec<u128>), DataError> {
    let snapshot = PlaceMarketSnapshot::new(rules, place, taste, locks)?;
    Ok((snapshot.want, snapshot.spare))
}

/// One pop's position for every good as the exchange counts it, without what its jobs lack (which is not a want of its own): what it
/// wants (a deficit against its target) and what it can offer (its spare and its shares of the buildings'), and whether it is hungry
/// (under [`FOOD_DAYS_KEPT`] days of food, rule 18).
pub(crate) struct TraderView {
    /// The deficit against its target, by good.
    pub(crate) deficit: Vec<u128>,
    /// The target, by good.
    pub(crate) target: Vec<u128>,
    /// The target its own prices are reckoned with in the market, by good ([`Book::price_target`]).
    pub(crate) price_target: Vec<u128>,
    /// What it could offer, by good.
    pub(crate) spare: Vec<u128>,
    /// The animals among that as they stand, by species, in the order in which the market takes them (CK-881).
    pub(crate) spare_animals: Vec<Vec<AnimalLot>>,
    /// Whether it lacks heat: a fuel is then a necessity, and otherwise wanted only as a comfort (CK-729).
    pub(crate) heat_lacking: bool,
    /// Whether it holds less than [`FOOD_DAYS_KEPT`] days of food.
    pub(crate) hungry: bool,
}

#[cfg(test)]
pub(crate) fn trader_view(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
) -> Result<TraderView, DataError> {
    trader_view_with_taste(rules, place, pop, None)
}

pub(crate) fn trader_view_with_taste(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<TraderView, DataError> {
    trader_view_with_locks(
        rules,
        place,
        pop,
        taste,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

pub(crate) fn trader_view_with_locks(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<TraderView, DataError> {
    let snapshot = PlaceMarketSnapshot::new(rules, place, taste, locks)?;
    Ok(snapshot.trader_view(rules, place, pop))
}

/// What the other pops of a place want of each good in its market, on the funded basis the market's own totals use ([`place_totals`]): what
/// a trader's home market has to give it is what is offered less what these pops claim.
#[cfg(test)]
fn market_claims_of_others_with_taste(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<Vec<u128>, DataError> {
    market_claims_of_others_with_locks(
        rules,
        place,
        pop,
        taste,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

#[cfg(test)]
pub(crate) fn market_claims_of_others_with_locks(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Vec<u128>, DataError> {
    let snapshot = PlaceMarketSnapshot::new(rules, place, taste, locks)?;
    Ok(snapshot.market_claims_of_others(rules.goods.len(), pop))
}
