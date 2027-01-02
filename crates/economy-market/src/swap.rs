//! Shared noon market books, inventory movement primitives, look snapshots, and entry points.
//!
//! The noon market core itself lives in [`crate::market`] (CK-473).

use crate::animal_lots::{AnimalLot, Stand};
use crate::food_lots::{KeptAgain, PlaceFood};
#[cfg(any(test, feature = "test-fixtures"))]
use crate::food_plan::short_of_food;
use crate::{
    DataError, EconomyState, PlaceState, Rules, comfort_groups, fuel, live_species, missing_data,
    ownership_shares::single_owner_index, pop_market_holding, pop_target_from_food, trade_data,
};
use std::collections::BTreeMap;

mod exchange;
mod under_year;
pub(crate) use under_year::Unpaid;
pub(crate) mod visit;
pub(crate) use crate::trade_data::expedition::max_fitting;
pub(crate) use exchange::{Coming, Exchange};
pub(crate) use visit::{Visit, capacity_bound};
#[cfg(test)]
mod tests;
#[cfg(test)]
mod turn_demand_tests;

/// Every owner pop's remaining want of each building's herds below standard, `[building][pop][species]` (CK-430): fixed when the
/// exchange begins, and spent by the animals the pops receive, in the buildings' order.
pub(crate) type HerdWants = Vec<Vec<Vec<u64>>>;

/// Runs every place's noon market at its current prices with no neighbours.
///
/// # Errors
/// The first data error, leaving `state` partly changed: the caller works on a copy.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn run_daily_swaps(rules: &Rules, state: &mut EconomyState) -> Result<(), DataError> {
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    run_daily_swaps_at_prices(rules, state, &prices)
}

#[cfg(any(test, feature = "test-fixtures"))]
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
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn run_noon_exchange(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(), DataError> {
    run_noon_exchange_with_locks(rules, state, prices, neighbours, now, None)
}

/// The same noon market using a caller-frozen place inventory view.
///
/// # Errors
/// Returns an error for inconsistent places, prices or locks.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn run_noon_exchange_with_locks(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
    reservations: Option<&[crate::contracts::PlaceEstateLocks]>,
) -> Result<(), DataError> {
    run_noon_exchange_traced(rules, state, prices, neighbours, now, reservations, None).map(|_| ())
}

/// Hold the noon market of every place and give each place's stock movements.
///
/// # Errors
/// Returns an error for inconsistent places, prices or locks.
pub fn run_noon_exchange_traced(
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
#[cfg(any(test, feature = "test-fixtures"))]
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
    /// Whether each pop holds less than [`crate::food_plan::FOOD_DAYS_KEPT`] days of food, counted once when the exchange begins (rule 18).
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
    #[cfg(any(test, feature = "test-fixtures"))]
    fn new(rules: &Rules, place: &PlaceState, opening: &[u64]) -> Result<Self, DataError> {
        Self::new_with(rules, place, opening, &[])
    }

    /// The day's book with a row after the pops' for each waiting expedition: what it holds to trade is its holding and what it is to
    /// bring home its want, so the shares and the sizes of a swap read it as they read a pop (T45).
    #[cfg(any(test, feature = "test-fixtures"))]
    fn new_with(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
    ) -> Result<Self, DataError> {
        Self::new_with_taste(rules, place, opening, visits, None)
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    fn new_with_taste(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        Self::new_with_views(rules, place, place, opening, visits, taste, None)
    }

    #[cfg(any(test, feature = "test-fixtures"))]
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
        let (job_goods, job_animals) = trade_data::lacks(rules, place);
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
    pub(crate) cover: crate::market::own_workshops::Cover,
    /// The units of grain that must be milled which they keep so, by building, household and good. They stay when the homes keep more or less.
    claimed: BTreeMap<(usize, usize, usize), u128>,
    /// The homes' food that the parts of food above are the rest of. Their orders and their own offers go by it too (CK-810).
    pub(crate) food: PlaceFood,
    /// Additional good IDs given a first helping when second sharing revised a home's mends (`CK-834` §4).
    pub(crate) revised_mends: Vec<Vec<usize>>,
}

impl BuildingParts {
    /// The buildings' shares with `visitors` rows after the pops' that hold none.
    #[cfg(any(test, feature = "test-fixtures"))]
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
        let claims = crate::market::own_workshops::Claims::standing(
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
    pub(crate) fn keep_for(
        &mut self,
        rules: &Rules,
        claims: &crate::market::own_workshops::Claims,
    ) {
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
            cover: crate::market::own_workshops::Cover::new(),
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
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn place_totals(
    rules: &Rules,
    place: &PlaceState,
) -> Result<(Vec<u128>, Vec<u128>), DataError> {
    place_totals_with_taste(rules, place, None)
}

/// As [`place_totals`], at the tastes and prices of a snapshot.
///
/// # Errors
/// Returns an error for an inconsistent place.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn place_totals_with_taste(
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
pub struct HouseholdMarket {
    /// What it wants to buy.
    pub want: Vec<u128>,
    /// What the market lets it sell: its spare, its share of its buildings' included, less its own want of the good.
    pub surplus: Vec<u128>,
}

/// Cached resident-only (`visitors = 0`) market snapshot for one place within a look pass (CK-532).
/// Never passed to live exchanges with visiting traders (which construct `BuildingParts` with
/// `visits.len()` visitor rows).
pub struct PlaceMarketSnapshot {
    book: Book,
    parts: BuildingParts,
    want: Vec<u128>,
    spare: Vec<u128>,
    households: Vec<HouseholdMarket>,
    /// The latitude that the homes' orders were made with.
    pub latitude_e4: Option<i32>,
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

    /// The market of a place as it stands, and the view of the place without its locked goods, where it has any.
    ///
    /// # Errors
    /// Returns an error for stock, owners or prices that do not fit the rules.
    pub fn new_with_supply_view(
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
    #[must_use]
    pub fn food(&self) -> &PlaceFood {
        &self.parts.food
    }

    /// Each household's side of the market, in the order of the pops.
    #[must_use]
    pub fn households(&self) -> &[HouseholdMarket] {
        &self.households
    }

    /// The wants and the spare of the whole place, by good.
    #[must_use]
    pub fn place_totals(&self) -> (&[u128], &[u128]) {
        (&self.want, &self.spare)
    }

    /// What every pop wants, with what it can pay for.
    ///
    /// # Panics
    /// Panics for a snapshot without its orders, which is never built.
    #[must_use]
    pub fn funded_orders(&self) -> &crate::budget::FundedOrders {
        self.book
            .funded
            .as_ref()
            .expect("PlaceMarketSnapshot always builds funded orders")
    }

    /// The market as one pop sees it: its own wishes and what it can offer.
    pub fn trader_view(&self, rules: &Rules, place: &PlaceState, pop: usize) -> TraderView {
        let goods = rules.goods.len();
        let (mut deficit, mut target, mut spare) = (
            vec![0_u128; goods],
            vec![0_u128; goods],
            vec![0_u128; goods],
        );
        let live = live_species(rules);
        let (_, job_animals) = trade_data::lacks(rules, place);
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

    /// What the other pops of the place want of each good together.
    #[must_use]
    pub fn market_claims_of_others(&self, goods: usize, pop: usize) -> Vec<u128> {
        let mut claims = vec![0_u128; goods];
        for other in (0..self.book.pops).filter(|other| *other != pop) {
            for (good, claim) in claims.iter_mut().enumerate() {
                *claim = claim.saturating_add(self.book.position(other, good).want);
            }
        }
        claims
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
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
/// (under `crate::food_plan::FOOD_DAYS_KEPT` days of food, rule 18).
pub struct TraderView {
    /// The deficit against its target, by good.
    pub deficit: Vec<u128>,
    /// The target, by good.
    pub target: Vec<u128>,
    /// The target its own prices are reckoned with in the market, by good (`Book::price_target`).
    pub price_target: Vec<u128>,
    /// What it could offer, by good.
    pub spare: Vec<u128>,
    /// The animals among that as they stand, by species, in the order in which the market takes them (CK-881).
    pub spare_animals: Vec<Vec<AnimalLot>>,
    /// Whether it lacks heat: a fuel is then a necessity, and otherwise wanted only as a comfort (CK-729).
    pub heat_lacking: bool,
    /// Whether it holds less than [`crate::food_plan::FOOD_DAYS_KEPT`] days of food.
    pub hungry: bool,
}

/// The market as one pop sees it: its own wishes and what it can offer.
///
/// # Errors
/// Returns an error for an inconsistent place.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn trader_view(rules: &Rules, place: &PlaceState, pop: usize) -> Result<TraderView, DataError> {
    trader_view_with_taste(rules, place, pop, None)
}

/// What a pop knows of its place when it trades, with the tastes of its culture where they are given.
///
/// # Errors
/// Returns an error when the saved state of the pop or the place does not fit the rules.
pub fn trader_view_with_taste(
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
