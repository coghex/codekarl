//! The daily swap between two pops of one place (CK-391, trade slice 3a).
//!
//! Once a day, at noon, each place's pops exchange goods: a pop short of a good swaps with a pop in the opposite position, one good
//! each way, in whole units, in near-equal value at the place's prices. A pop's market capacity comes from the buildings it owns, and
//! a swap spends the starter's. Nothing here is saved: spare, want and capacity are worked out afresh at each exchange.

use std::collections::BTreeMap;

use crate::expedition::Expedition;
use crate::{
    DataError, EconomyState, PlaceState, Rules, building_good_cap, building_market_holding,
    building_market_sells, fuel, herd_wants, live_species, missing_data, mul_div_floor,
    pop_market_holding, pop_store_limits, pop_target_from_food, receipt_capacity_ml,
    receive_building, receive_pop, resolve_owner_shares, room_by_cap_and_volume, trade,
    volume_used,
};

/// Every owner pop's remaining want of each building's herds below standard, `[building][pop][species]` (CK-430): fixed when the
/// exchange begins, and spent by the animals the pops receive, in the buildings' order.
type HerdWants = Vec<Vec<Vec<u64>>>;

/// Runs every place's exchange.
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
    let mut visits = vec![Vec::new(); state.places.len()];
    exchange_phases(
        rules,
        state,
        prices,
        &BTreeMap::new(),
        &mut visits,
        &BTreeMap::new(),
        &[],
    )
}

/// Runs both exchange phases over one set of opening books and market capacities.
#[cfg(test)]
pub(crate) fn run_neighbour_swaps_at_prices(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
) -> Result<(), DataError> {
    let mut visits = vec![Vec::new(); state.places.len()];
    exchange_phases(
        rules,
        state,
        prices,
        neighbours,
        &mut visits,
        &BTreeMap::new(),
        &[],
    )
}

/// The noon's exchange at every place, with the expeditions that have arrived at one by 11:00 taking part there (11c.1 rule 3): they are
/// taken from their home places for the exchange, trade, load for home and start back, and are put back (CK-432).
pub(crate) fn run_noon_exchange(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(), DataError> {
    let cultures = state.culture_goods.clone();
    let mut presence = Vec::with_capacity(state.places.len());
    if !cultures.is_empty() {
        for place in &state.places {
            presence.push(
                place
                    .market
                    .day_presence(rules.goods.len())
                    .ok_or_else(|| {
                        missing_data("market.presence".into(), "invalid saved snapshot")
                    })?,
            );
        }
    }
    let mut visits = take_visits(rules, state, now)?;
    exchange_phases(
        rules,
        state,
        prices,
        neighbours,
        &mut visits,
        &cultures,
        &presence,
    )?;
    for visit in visits.into_iter().flatten() {
        let list = &mut state.places[visit.home].trade.expeditions;
        let at = list
            .iter()
            .position(|other| other.number > visit.expedition.number)
            .unwrap_or(list.len());
        list.insert(at, visit.expedition);
    }
    Ok(())
}

/// Takes from every place the expeditions that are waiting at their destination and arrived by 11:00 (before `now`, the noon hour),
/// grouped by destination in the order they arrived and then by number.
fn take_visits(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
) -> Result<Vec<Vec<Visit>>, DataError> {
    let mut visits: Vec<Vec<Visit>> = vec![Vec::new(); state.places.len()];
    for home in 0..state.places.len() {
        let mut index = 0;
        while index < state.places[home].trade.expeditions.len() {
            let expedition = &state.places[home].trade.expeditions[index];
            let ready = expedition.phase == crate::Phase::Waiting
                && !expedition.traded
                && expedition.arrived.is_some_and(|hour| hour < now);
            if !ready {
                index += 1;
                continue;
            }
            let destination = expedition.plan.destination as usize;
            let expedition = state.places[home].trade.expeditions.remove(index);
            visits[destination].push(Visit::new(rules, &state.places[home], home, expedition)?);
        }
    }
    for list in &mut visits {
        list.sort_by_key(|visit| (visit.expedition.arrived, visit.expedition.number));
    }
    Ok(visits)
}

/// Runs both exchange phases, the visitors of each place starting first in its local pass.
#[expect(
    clippy::too_many_lines,
    reason = "The two ordered phases share the same opening state and allocations."
)]
fn exchange_phases(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    visits: &mut [Vec<Visit>],
    cultures: &BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
    presence: &[Vec<bool>],
) -> Result<(), DataError> {
    if prices.len() != state.places.len() {
        return Err(missing_data(
            "swap.prices".to_owned(),
            "price dimensions do not match places",
        ));
    }
    let count = state.places.len();
    let mut adjacent = vec![vec![false; count]; count];
    for (a, place) in state.places.iter().enumerate() {
        if let Some(list) = neighbours.get(&place.id) {
            for other in list {
                if other.distance_m < 4000
                    && let Some(b) = state.places.iter().position(|p| p.id == other.id)
                    && a != b
                {
                    adjacent[a][b] = true;
                    adjacent[b][a] = true;
                }
            }
        }
    }
    if adjacent
        .iter()
        .all(|row| row.iter().all(|neighbour| !neighbour))
    {
        for (index, (place, opening)) in state.places.iter_mut().zip(prices).enumerate() {
            let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts)
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?;
            let taste = (!cultures.is_empty()).then(|| crate::TasteSnapshot {
                cultures,
                present: &presence[index],
            });
            visits[index] = run_place_exchange_with_taste(
                rules,
                place,
                opening,
                std::mem::take(&mut visits[index]),
                taste.as_ref(),
                locks,
            )?;
        }
        return Ok(());
    }
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| state.places[a].id.cmp(&state.places[b].id));
    let mut days = state
        .places
        .iter()
        .zip(prices)
        .enumerate()
        .map(|(index, (place, opening))| {
            let taste = (!cultures.is_empty()).then(|| crate::TasteSnapshot {
                cultures,
                present: &presence[index],
            });
            let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts)
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?;
            PlaceDay::new_with_locks(
                rules,
                place,
                opening,
                std::mem::take(&mut visits[index]),
                taste.as_ref(),
                locks,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut shares = NeighbourShares::new(&days, &state.places, &adjacent, rules.goods.len())?;
    for second in [false, true] {
        if second {
            shares.second_pass(&days, &adjacent)?;
        }
        for &a in &order {
            days[a].shares.scarce.clone_from(&shares.scarce[a]);
            days[a].shares.left.clone_from(&shares.left[a][a]);
            days[a]
                .shares
                .left_visitor
                .clone_from(&shares.left_visitor[a]);
            days[a].shares.pooled.clone_from(&shares.pooled[a]);
            days[a].local_pass(rules, &mut state.places[a], second)?;
            shares.left[a][a].clone_from(&days[a].shares.left);
            shares.left_visitor[a].clone_from(&days[a].shares.left_visitor);
        }
        for (i, &a) in order.iter().enumerate() {
            for &b in &order[i + 1..] {
                if !adjacent[a][b] {
                    continue;
                }
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                let (places_a, places_b) = state.places.split_at_mut(hi);
                let (days_a, days_b) = days.split_at_mut(hi);
                let (low_p, high_p) = (&mut places_a[lo], &mut places_b[0]);
                let (low_d, high_d) = (&mut days_a[lo], &mut days_b[0]);
                if a == lo {
                    neighbour_turn(
                        rules,
                        low_p,
                        high_p,
                        low_d,
                        high_d,
                        &mut shares,
                        a,
                        b,
                        second,
                    )?;
                    neighbour_turn(
                        rules,
                        high_p,
                        low_p,
                        high_d,
                        low_d,
                        &mut shares,
                        b,
                        a,
                        second,
                    )?;
                } else {
                    neighbour_turn(
                        rules,
                        high_p,
                        low_p,
                        high_d,
                        low_d,
                        &mut shares,
                        a,
                        b,
                        second,
                    )?;
                    neighbour_turn(
                        rules,
                        low_p,
                        high_p,
                        low_d,
                        high_d,
                        &mut shares,
                        b,
                        a,
                        second,
                    )?;
                }
            }
        }
    }
    for (index, day) in days.into_iter().enumerate() {
        visits[index] = day.finish(rules, &mut state.places[index])?;
    }
    Ok(())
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
    )?;
    Ok(Position {
        spare: holding.saturating_sub(target),
        want: target.saturating_sub(holding),
    })
}

/// Each pop's market capacity for the day in millilitres (rules 5 to 8): a building's units times its number, split among the pops
/// by their owner shares (largest remainder, the earlier pop on a tie), summed over the pop's buildings.
pub(crate) fn market_capacities(rules: &Rules, place: &PlaceState) -> Result<Vec<u128>, DataError> {
    let mut capacity = vec![0_u128; place.pops.len()];
    let mut resolved = place.clone();
    for (index, building) in place.buildings.iter().enumerate() {
        let per_unit = rules
            .buildings
            .iter()
            .find(|definition| definition.id == building.kind)
            .map_or(0, |definition| definition.market_capacity_ml_per_unit);
        if per_unit == 0 || building.units == 0 {
            continue;
        }
        if building.employment.len() != place.pops.len() {
            return Err(missing_data(
                format!("places.{}.buildings.{}.employment", place.id, building.kind),
                "employment dimensions do not match place pops",
            ));
        }
        // Units (u32) times the per-unit allowance (u64) fit in u128.
        let total = u128::from(building.units) * u128::from(per_unit);
        let weights = resolve_owner_shares(&mut resolved, index)?;
        let shares = wide_shares(total, &weights)
            .map_err(|problem| missing_data("swap.capacity".to_owned(), problem))?;
        for (pop_index, share) in shares.into_iter().enumerate() {
            capacity[pop_index] += share;
        }
    }
    Ok(capacity)
}

/// `largest_remainder` for a total as wide as u128: each share is the total times its weight over the weights' sum, rounded down, and
/// the units left over go one each to the largest remainders, the earlier pop on a tie. The product is never formed whole: the total
/// is divided by the sum first, so any total and any weights that fit are shared exactly.
pub(crate) fn wide_shares(total: u128, weights: &[u64]) -> Result<Vec<u128>, &'static str> {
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

/// The goods in the order a pop works its wants (rule 16): goods with a hunger value first, then the least bulky for its worth (the
/// smaller volume for one value unit at the day's price), equal goods in the goods' order.
#[cfg(test)]
pub(crate) fn want_order(rules: &Rules, prices_milli: &[u64]) -> Vec<usize> {
    want_order_at_prices(rules, prices_milli, prices_milli)
}

fn want_order_at_prices(rules: &Rules, prices_milli: &[u64], opening: &[u64]) -> Vec<usize> {
    let mut order = (0..rules.goods.len()).collect::<Vec<_>>();
    let live = live_species(rules);
    order.sort_by(|&left, &right| {
        let (a, b) = (&rules.goods[left], &rules.goods[right]);
        let group = |g: &crate::Good, index: usize| {
            if g.kcal > 0 {
                0
            } else if g.category_supplied("fuel", 1) > 0 {
                1
            } else if g.clothing_person_days > 0 {
                2
            } else if live[index].is_some() {
                // A herd's want for an animal ranks after food and fuel and before the comforts (CK-430, r163).
                3
            } else {
                4
            }
        };
        let food = group(a, left).cmp(&group(b, right));
        if group(a, left) == 1 && group(b, right) == 1 {
            return (u128::from(opening[left]) * b.category_supplied("fuel", 1))
                .cmp(&(u128::from(opening[right]) * a.category_supplied("fuel", 1)))
                .then(left.cmp(&right));
        }
        if group(a, left) == 2 && group(b, right) == 2 {
            return (u128::from(opening[left]) * u128::from(b.clothing_person_days))
                .cmp(&(u128::from(opening[right]) * u128::from(a.clothing_person_days)))
                .then(left.cmp(&right));
        }
        // volume_a / price_a against volume_b / price_b, cross-multiplied.
        let bulk = (u128::from(a.volume_ml) * u128::from(prices_milli[right]))
            .cmp(&(u128::from(b.volume_ml) * u128::from(prices_milli[left])));
        food.then(bulk).then(left.cmp(&right))
    });
    order
}

/// What every pop of the place holds and aims at for the day's exchange. Targets do not change in it; monastery follow the swaps, a
/// pop's holding being its store and its account together, which a swap moves goods into and out of but never between.
pub(crate) struct Book {
    fuel_round: u8,
    /// How many rows are the place's pops; the rows after them are the waiting expeditions' (CK-432).
    pops: usize,
    target: Vec<Vec<u128>>,
    holding: Vec<Vec<u128>>,
    /// Whether each pop holds less than 60 days of food, counted once when the exchange begins (rule 18).
    hungry: Vec<bool>,
    fuel: Vec<Vec<Option<Position>>>,
    fuel_prices: Vec<u64>,
    funded: Option<Vec<Vec<crate::budget::Want>>>,
    fuel_data: Vec<(u128, u64)>,
    clothing_data: Vec<(u128, u64)>,
    /// Whether each good is a live animal: a pop's want for one is its herds' shortfall, it holds none, and what it receives joins a
    /// herd (CK-430).
    live: Vec<bool>,
    /// What each pop has been paid into a building's communal stock for an animal sold from its herd, by good (CK-430): spent from
    /// the pop's want of the good, though it is no part of the pop's own holding, so one want is settled once.
    communal: Vec<Vec<u128>>,
    /// What each pop's waiting jobs still lack of each good, which the pop wants on top of its own target and which is spent by the
    /// goods it receives for them (r5 3.4: goods got for a job go to the job). Animals are in the pop's want of the animal.
    lack: Vec<Vec<u128>>,
}

/// Parts of a receipt routed outside the resident's personal store.
#[derive(Clone, Copy, Default)]
struct RoutedReceipt {
    job: u64,
    building_input: u64,
}

impl Book {
    /// A book of the given targets and monastery, for the tests that set a pair's positions directly.
    #[cfg(test)]
    pub(crate) fn from_parts(target: Vec<Vec<u128>>, holding: Vec<Vec<u128>>) -> Self {
        let hungry = vec![false; target.len()];
        let fuel = target.iter().map(|row| vec![None; row.len()]).collect();
        let live = vec![false; target.first().map_or(0, Vec::len)];
        let (target_height, target_width) = (target.len(), target.first().map_or(0, Vec::len));
        Self {
            fuel_round: 0,
            pops: target_height,
            target,
            holding,
            fuel,
            fuel_prices: Vec::new(),
            funded: None,
            fuel_data: Vec::new(),
            clothing_data: Vec::new(),
            hungry,
            live,
            communal: vec![vec![0; target_width]; target_height],
            lack: vec![vec![0; target_width]; target_height],
        }
    }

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

    #[expect(
        clippy::too_many_lines,
        reason = "The physical and spendable views build one consistent market snapshot."
    )]
    fn new_with_views(
        rules: &Rules,
        place: &PlaceState,
        supply: &PlaceState,
        opening: &[u64],
        visits: &[Visit],
        taste: Option<&crate::TasteSnapshot<'_>>,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Result<Self, DataError> {
        let rows = place.pops.len() + visits.len();
        let (funded, food_by_pop) =
            crate::budget::orders_with_views(rules, place, supply, opening, taste)?;
        let mut book = Self {
            fuel_round: 0,
            pops: place.pops.len(),
            target: Vec::with_capacity(rows),
            holding: Vec::with_capacity(rows),
            hungry: Vec::with_capacity(rows),
            fuel: Vec::new(),
            fuel_prices: opening.to_vec(),
            funded: Some(funded),
            fuel_data: rules
                .goods
                .iter()
                .map(|g| (g.category_supplied("fuel", 1), g.base_price))
                .collect(),
            clothing_data: rules
                .goods
                .iter()
                .map(|g| (u128::from(g.clothing_person_days) * 10, g.base_price))
                .collect(),
            live: live_species(rules).iter().map(Option::is_some).collect(),
            communal: vec![vec![0; rules.goods.len()]; rows],
            lack: vec![vec![0; rules.goods.len()]; rows],
        };
        let live = live_species(rules);
        let wants = herd_wants(rules, place)?;
        let (job_goods, job_animals) = trade::lacks(rules, place);
        for (pop_index, pop) in place.pops.iter().enumerate() {
            let food_targets = &food_by_pop[pop_index];
            let comfort_targets = if let Some(snapshot) = taste {
                let culture = snapshot
                    .cultures
                    .get(&pop.culture)
                    .ok_or_else(|| missing_data("market.culture".into(), "culture is missing"))?;
                Some(crate::live_comfort_targets_cultured(
                    rules,
                    pop,
                    culture,
                    snapshot.present,
                )?)
            } else {
                None
            };
            let mut target = Vec::with_capacity(rules.goods.len());
            let mut holding = Vec::with_capacity(rules.goods.len());
            // The alms rule's count: less than 60 days of food, the store and the account, the pantry left out.
            let mut food = 0_u128;
            for (good_index, good) in rules.goods.iter().enumerate() {
                let held = pop_market_holding(supply, pop_index, good_index)?;
                if good.category_supplied("fuel", 1) > 0 {
                    target.push(0);
                    holding.push(held);
                } else if let Some(species) = live[good_index] {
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
                    target.push(if let Some(comfort) = &comfort_targets {
                        food_targets[good_index].max(comfort[good_index])
                    } else {
                        pop_target_from_food(rules, pop, good_index, food_targets[good_index])?
                    });
                    holding.push(held);
                }
                food = held
                    .checked_mul(u128::from(good.kcal))
                    .and_then(|value| food.checked_add(value))
                    .ok_or_else(|| missing_data("swap.food".to_owned(), "food value overflow"))?;
            }
            book.lack[pop_index] = job_goods[pop_index]
                .iter()
                .map(|lack| u128::from(*lack))
                .collect();
            food = food
                .checked_add(
                    pop.consumption
                        .pantry_kcal
                        .iter()
                        .map(|&v| u128::from(v))
                        .sum(),
                )
                .ok_or_else(|| missing_data("swap.food".into(), "food total overflow"))?;
            let (cells, _) = crate::food_energy::household_burn(rules, place, pop_index)
                .ok_or_else(|| missing_data("swap.food".into(), "invalid cohort"))?;
            let burn = cells.into_iter().fold(
                num_rational::BigRational::from_integer(0.into()),
                |sum, cell| sum + cell.food_burn,
            );
            book.hungry.push(
                burn > num_rational::BigRational::from_integer(0.into())
                    && num_rational::BigRational::from_integer(food.into())
                        < burn * num_bigint::BigInt::from(60),
            );
            book.target.push(target);
            book.holding.push(holding);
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
        Ok(book)
    }

    fn refresh_fuel(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        pop_index: usize,
        locks: Option<&crate::contracts::PlaceEstateLocks>,
    ) -> Result<(), DataError> {
        let pop = &place.pops[pop_index];
        let available = if let Some(locks) = locks.filter(|locks| !locks.is_empty()) {
            Some(
                pop.stock
                    .iter()
                    .enumerate()
                    .map(|(good, &amount)| {
                        locks
                            .personal_available(pop_index, good, amount)
                            .ok_or_else(|| {
                                missing_data("swap.estate".into(), "invalid personal lock")
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        } else {
            None
        };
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
        let paid_heat = rules
            .goods
            .iter()
            .enumerate()
            .map(|(i, good)| self.communal[pop_index][i] * good.category_supplied("fuel", 1))
            .sum::<u128>();
        let short = target
            .saturating_sub(holding.saturating_sub(u128::from(pop.consumption.comfort_milli)))
            .saturating_sub(paid_heat);
        self.fuel[pop_index] = rules
            .goods
            .iter()
            .enumerate()
            .map(|(i, good)| {
                let supply = good.category_supplied("fuel", 1);
                (supply > 0).then(|| Position {
                    spare: u128::from(spare[i]),
                    want: short.div_ceil(supply),
                })
            })
            .collect();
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
        Ok(())
    }

    fn raw_position(&self, pop: usize, good: usize) -> Position {
        let lack = self.lack[pop][good];
        if let Some(position) = self.fuel[pop][good] {
            Position {
                spare: position.spare,
                want: position.want + lack,
            }
        } else {
            let paid = self.communal[pop][good];
            let (target, holding) = (self.target[pop][good], self.holding[pop][good]);
            Position {
                spare: holding.saturating_sub(target),
                want: target.saturating_sub(holding).saturating_sub(paid) + lack,
            }
        }
    }

    pub(crate) fn position(&self, pop: usize, good: usize) -> Position {
        let old = self.raw_position(pop, good);
        let Some(rows) = self.funded.as_ref().and_then(|rows| rows.get(pop)) else {
            return old;
        };
        let (supply, base) = self.fuel_data[good];
        let (clothing_supply, clothing_base) =
            self.clothing_data.get(good).copied().unwrap_or((0, 0));
        let mut heat = 0_u128;
        let mut value = 0_u128;
        let mut comfort_heat = 0_u128;
        let mut comfort_value = 0_u128;
        let mut clothing_units = 0_u128;
        let mut clothing_value = 0_u128;
        let mut want = 0_u128;
        for row in rows {
            match row.destination {
                crate::budget::Destination::Fuel if supply > 0 && self.fuel_round != 2 => {
                    heat = heat.saturating_add(row.funded);
                    value = value.saturating_add(row.funded_value);
                }
                crate::budget::Destination::ComfortFuel if supply > 0 && self.fuel_round != 1 => {
                    comfort_heat = comfort_heat.saturating_add(row.funded);
                    comfort_value = comfort_value.saturating_add(row.funded_value);
                }
                crate::budget::Destination::Clothing if clothing_supply > 0 => {
                    clothing_units = clothing_units.saturating_add(row.funded);
                    clothing_value = clothing_value.saturating_add(row.funded_value);
                }
                crate::budget::Destination::Household(g)
                | crate::budget::Destination::Herd { good: g, .. }
                | crate::budget::Destination::BuildingInput { good: g, .. }
                | crate::budget::Destination::Job { good: g, .. }
                    if g == good =>
                {
                    want = want.saturating_add(row.funded);
                }
                _ => {}
            }
        }
        Position {
            spare: old.spare,
            want: want
                .saturating_add(crate::budget::fuel_loads(heat, value, supply, base))
                .saturating_add(crate::budget::fuel_loads(
                    comfort_heat,
                    comfort_value,
                    supply,
                    base,
                ))
                .saturating_add(crate::budget::fuel_loads(
                    clothing_units,
                    clothing_value,
                    clothing_supply,
                    clothing_base,
                )),
        }
    }

    /// Removes routed job and building inputs from the credited personal holding; jobs also lack that much less.
    fn deliver(&mut self, pop: usize, good: usize, routed: RoutedReceipt) {
        if routed.job == 0 && routed.building_input == 0 {
            return;
        }
        self.lack[pop][good] -= u128::from(routed.job);
        if self.fuel[pop][good].is_none() {
            self.holding[pop][good] -= u128::from(routed.job) + u128::from(routed.building_input);
        }
    }

    /// Follows one side of a made swap; a building payment settles want without entering the pop's holding.
    #[expect(
        clippy::too_many_arguments,
        reason = "A side records both goods, amounts and their source and receipt destination."
    )]
    fn settle_side(
        &mut self,
        pop: usize,
        give_good: usize,
        give: u64,
        own_source: bool,
        get_good: usize,
        get: u64,
        to_building: bool,
    ) {
        if own_source {
            self.holding[pop][give_good] -= u128::from(give);
        }
        if to_building {
            self.communal[pop][get_good] += u128::from(get);
        } else if pop >= self.pops || self.funded.is_none() || !self.live[get_good] {
            // A resident's purchased head belongs to its funded herd or job, not its offer.
            self.holding[pop][get_good] += u128::from(get);
        }
    }

    fn settle(&mut self, trade: Trade) {
        self.settle_side(
            trade.starter,
            trade.give_good,
            trade.give_units,
            trade.starter_source == 0,
            trade.get_good,
            trade.get_units,
            trade.get_to_building.is_some(),
        );
        self.settle_side(
            trade.partner,
            trade.get_good,
            trade.get_units,
            trade.partner_source == 0,
            trade.give_good,
            trade.give_units,
            trade.give_to_building.is_some(),
        );
    }
}

/// Building shares are fixed at the start of the exchange and only decrease.
pub(super) struct BuildingParts {
    pub(super) spare: Vec<Vec<Vec<u128>>>,
    held: Vec<Vec<Vec<u128>>>,
}

impl BuildingParts {
    #[cfg(test)]
    fn new(rules: &Rules, place: &PlaceState, opening: &[u64]) -> Result<Self, DataError> {
        Self::new_with(rules, place, opening, 0)
    }

    /// The buildings' shares with `visitors` rows after the pops' that hold none.
    pub(super) fn new_with(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: usize,
    ) -> Result<Self, DataError> {
        let sells = building_market_sells(rules, place, opening)?;
        let mut spare = vec![
            vec![vec![0; rules.goods.len()]; place.pops.len() + visitors];
            place.buildings.len()
        ];
        let mut held = spare.clone();
        let mut resolved = place.clone();
        for (b, building) in place.buildings.iter().enumerate() {
            let weights = resolve_owner_shares(&mut resolved, b)?;
            for good in 0..rules.goods.len() {
                let amount = building_market_holding(rules, place, building, good)?;
                let offer = sells[b][good];
                let shares = wide_shares(offer, &weights)
                    .map_err(|e| missing_data("swap.parts".to_owned(), e))?;
                let monastery = wide_shares(amount, &weights)
                    .map_err(|e| missing_data("swap.parts".to_owned(), e))?;
                for pop in 0..place.pops.len() {
                    spare[b][pop][good] = shares[pop];
                    held[b][pop][good] = monastery[pop];
                }
            }
        }
        Ok(Self { spare, held })
    }

    fn source(&self, book: &Book, source: usize, pop: usize, good: usize) -> u128 {
        if source == 0 {
            book.position(pop, good).spare
        } else {
            self.spare[source - 1][pop][good]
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

/// Daily ceilings for scarce goods. Non-scarce goods have no ceiling.
struct Shares {
    scarce: Vec<bool>,
    left: Vec<Vec<u128>>,
    /// What each claimant may still receive from the expeditions waiting at the place, apart from `left` (what it may receive from the
    /// pops), where the good's stock is not one pool: stock a visitor holds serves only the local claimants, and a claimant's share of
    /// it must not be spent on stock that is reserved for a neighbour (11c.4 rule 15).
    left_visitor: Vec<Vec<u128>>,
    /// Whether a good's shares are one pool (`left` serves every seller) or two (`left` for pops, `left_visitor` for visitors).
    pooled: Vec<bool>,
    claimants: Vec<Vec<bool>>,
    wealth: Vec<(u128, u128)>,
}

impl Shares {
    fn eligible(book: &Book, parts: &BuildingParts, pop: usize, good: usize) -> bool {
        book.position(pop, good).want > 0
            && (0..book.holding.len()).any(|holder| {
                holder != pop
                    // Two waiting expeditions never swap with each other: the exchange runs no such swap.
                    && !(pop >= book.pops && holder >= book.pops)
                    && parts.total(book, holder, good) > 0
                    && (0..book.target[pop].len()).any(|payment| {
                        payment != good
                            && parts.total(book, pop, payment) > 0
                            && book.position(holder, payment).want > 0
                    })
            })
    }

    #[cfg(test)]
    fn new(book: &Book, parts: &BuildingParts, place: &PlaceState) -> Result<Self, DataError> {
        Self::new_with(book, parts, place, &[])
    }

    fn new_with(
        book: &Book,
        parts: &BuildingParts,
        place: &PlaceState,
        visits: &[Visit],
    ) -> Result<Self, DataError> {
        let pops = book.holding.len();
        let goods = place.prices_milli.len();
        let overflow = || missing_data("swap.shares".to_owned(), "share or wealth overflow");
        let mut wealth = Vec::with_capacity(pops);
        for pop in 0..place.pops.len() {
            let mut value = 0_u128;
            for good in 0..goods {
                let mut held = pop_market_holding(place, pop, good)?;
                for building in &parts.held {
                    held = held.checked_add(building[pop][good]).ok_or_else(overflow)?;
                }
                value = held
                    .checked_mul(u128::from(place.prices_milli[good]))
                    .and_then(|v| value.checked_add(v))
                    .ok_or_else(overflow)?;
            }
            let people = Exchange::people(place, pop)?;
            wealth.push((value, u128::from(people.max(1))));
        }
        // A visiting trader's wealth is what its pop holds at home and aboard, at this place's prices (r5 3.7).
        for visit in visits {
            let mut value = 0_u128;
            for (good, held) in visit.holds.iter().enumerate() {
                value = held
                    .checked_mul(u128::from(place.prices_milli[good]))
                    .and_then(|v| value.checked_add(v))
                    .ok_or_else(overflow)?;
            }
            wealth.push((value, u128::from(visit.people.max(1))));
        }
        let mut result = Self {
            scarce: vec![false; goods],
            left: vec![vec![0; goods]; pops],
            left_visitor: vec![vec![0; goods]; pops],
            pooled: vec![true; goods],
            claimants: vec![vec![false; goods]; pops],
            wealth,
        };
        for good in 0..goods {
            let eligible: Vec<bool> = (0..pops)
                .map(|p| Self::eligible(book, parts, p, good))
                .collect();
            let mut demand = 0_u128;
            let mut supply = 0_u128;
            for (p, &is_eligible) in eligible.iter().enumerate() {
                if is_eligible {
                    demand = demand
                        .checked_add(book.position(p, good).want)
                        .ok_or_else(overflow)?;
                }
                supply = supply
                    .checked_add(parts.total(book, p, good))
                    .ok_or_else(overflow)?;
                result.claimants[p][good] = is_eligible;
            }
            if demand > supply {
                result.scarce[good] = true;
                result.allocate(book, good, &eligible, supply, demand)?;
            }
        }
        Ok(result)
    }

    fn allocate(
        &mut self,
        book: &Book,
        good: usize,
        eligible: &[bool],
        supply: u128,
        demand: u128,
    ) -> Result<(), DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "share overflow");
        let mut assigned = 0_u128;
        for (p, &yes) in eligible.iter().enumerate() {
            let want = book.position(p, good).want;
            let share = if !yes {
                0
            } else if supply >= demand {
                want
            } else {
                mul_div_floor(supply, want, demand).ok_or_else(overflow)?
            };
            self.left[p][good] = share;
            assigned = assigned.checked_add(share).ok_or_else(overflow)?;
        }
        if supply < demand {
            let mut order: Vec<usize> = (0..eligible.len()).filter(|&p| eligible[p]).collect();
            order.sort_by(|&a, &b| {
                let (av, ap) = self.wealth[a];
                let (bv, bp) = self.wealth[b];
                (bv / bp)
                    .cmp(&(av / ap))
                    .then_with(|| ((bv % bp) * ap).cmp(&((av % ap) * bp)))
                    .then(a.cmp(&b))
            });
            let mut remain = supply - assigned;
            for p in order {
                if remain == 0 {
                    break;
                }
                if self.left[p][good] < book.position(p, good).want {
                    self.left[p][good] += 1;
                    remain -= 1;
                }
            }
        }
        Ok(())
    }

    fn second_pass(&mut self, book: &Book, parts: &BuildingParts) -> Result<(), DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "second share overflow");
        for good in 0..self.scarce.len() {
            if !self.scarce[good] {
                continue;
            }
            let eligible: Vec<bool> = (0..book.holding.len())
                .map(|p| {
                    self.claimants[p][good]
                        && self.left[p][good] == 0
                        && Self::eligible(book, parts, p, good)
                })
                .collect();
            let mut demand = 0_u128;
            let mut supply = 0_u128;
            for (p, &yes) in eligible.iter().enumerate() {
                if yes {
                    demand = demand
                        .checked_add(book.position(p, good).want)
                        .ok_or_else(overflow)?;
                }
                supply = supply
                    .checked_add(parts.total(book, p, good))
                    .ok_or_else(overflow)?;
            }
            self.allocate(book, good, &eligible, supply, demand)?;
        }
        Ok(())
    }

    /// What a claimant may still receive of a good, from a waiting expedition (`from_visitor`) or from a pop.
    fn limit(&self, pop: usize, good: usize, from_visitor: bool) -> u128 {
        if !self.scarce[good] {
            u128::MAX
        } else if from_visitor && !self.pooled[good] {
            self.left_visitor[pop][good]
        } else {
            self.left[pop][good]
        }
    }

    fn receive(&mut self, pop: usize, good: usize, units: u64, from_visitor: bool) {
        if self.scarce[good] {
            let spent = if from_visitor && !self.pooled[good] {
                &mut self.left_visitor[pop][good]
            } else {
                &mut self.left[pop][good]
            };
            *spent -= u128::from(units);
        }
    }
}

/// How many claimant rows of the place `source` take part in the allocation of the place `holder`'s stock: at the holder itself its
/// pops and the expeditions waiting there (CK-432), whose rows come after the pops'; at a neighbour only its pops, since a visitor
/// trades only where it has arrived.
fn rows(days: &[PlaceDay], holder: usize, source: usize) -> usize {
    if source == holder {
        days[source].book.holding.len()
    } else {
        days[source].book.pops
    }
}

/// A claimant of a good's stock at a holder, and which of the two stock pools it may still be given a share of (see
/// [`NeighbourShares::allocate`]).
struct Claim {
    source: usize,
    pop: usize,
    want: u128,
    resident: bool,
    visitor: bool,
}

/// Scarcity allocations for each holder place, over local and directly neighbouring claimants.
struct NeighbourShares {
    scarce: Vec<Vec<bool>>,
    left: Vec<Vec<Vec<Vec<u128>>>>,
    /// For each holder, each local claimant row's share of the stock waiting visitors hold (see [`Shares::left_visitor`]).
    left_visitor: Vec<Vec<Vec<u128>>>,
    /// For each holder and good, whether its shares are one pool or two.
    pooled: Vec<Vec<bool>>,
    claimants: Vec<Vec<Vec<Vec<bool>>>>,
    wealth: Vec<Vec<(u128, u128)>>,
}

impl NeighbourShares {
    /// Whether the seller `seller` of the holder's day could swap a unit of `good` with the claimant `pop` of the day `claimant`: it has
    /// some, and the claimant has something it wants in return. A waiting expedition never swaps with another one.
    fn can_sell(
        days: &[PlaceDay],
        holder: usize,
        seller: usize,
        claimant_day: usize,
        pop: usize,
        good: usize,
    ) -> bool {
        let (origin, claimant) = (&days[holder], &days[claimant_day]);
        if claimant_day == holder
            && (seller == pop || (seller >= origin.book.pops && pop >= origin.book.pops))
        {
            return false;
        }
        origin.parts.total(&origin.book, seller, good) > 0
            && (0..origin.book.target[seller].len()).any(|payment| {
                payment != good
                    && claimant.parts.total(&claimant.book, pop, payment) > 0
                    && origin.book.position(seller, payment).want > 0
            })
    }

    fn eligible(
        days: &[PlaceDay],
        adjacent: &[Vec<bool>],
        holder: usize,
        source: usize,
        pop: usize,
        good: usize,
    ) -> bool {
        let claimant = &days[source];
        if (source != holder && !adjacent[holder][source])
            || claimant.book.position(pop, good).want == 0
        {
            return false;
        }
        // The stock a neighbour can claim is the holder's pops'; a local claimant may also claim a waiting visitor's cargo.
        let sellers = if source == holder {
            days[holder].book.holding.len()
        } else {
            days[holder].book.pops
        };
        (0..sellers).any(|seller| Self::can_sell(days, holder, seller, source, pop, good))
    }

    /// What the visitors waiting at the holder can swap with the local claimants `claimants` (pop and want): the stock of those that
    /// some local claimant could buy from, and for each claimant whether it is one that could. Stock a visitor cannot trade to any
    /// of them covers no demand.
    fn visitor_side(
        days: &[PlaceDay],
        holder: usize,
        good: usize,
        claimants: &[(usize, u128)],
    ) -> (u128, Vec<bool>) {
        let day = &days[holder];
        let mut usable = 0_u128;
        let mut served = vec![false; claimants.len()];
        for seller in day.book.pops..day.book.holding.len() {
            let stock = day.parts.total(&day.book, seller, good);
            let mut any = false;
            for (index, (pop, _)) in claimants.iter().enumerate() {
                if *pop < day.book.pops && Self::can_sell(days, holder, seller, holder, *pop, good)
                {
                    served[index] = true;
                    any = true;
                }
            }
            if any {
                usable = usable.saturating_add(stock);
            }
        }
        (usable, served)
    }

    fn new(
        days: &[PlaceDay],
        places: &[PlaceState],
        adjacent: &[Vec<bool>],
        goods: usize,
    ) -> Result<Self, DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "share or wealth overflow");
        // Each place's wealth by row is the one its own day's shares worked out, visitors' rows included.
        let wealth: Vec<Vec<(u128, u128)>> =
            days.iter().map(|day| day.shares.wealth.clone()).collect();
        let mut out = Self {
            scarce: vec![vec![false; goods]; places.len()],
            left_visitor: (0..places.len())
                .map(|holder| vec![vec![0; goods]; rows(days, holder, holder)])
                .collect(),
            pooled: vec![vec![true; goods]; places.len()],
            left: places
                .iter()
                .enumerate()
                .map(|(holder, _)| {
                    places
                        .iter()
                        .enumerate()
                        .map(|(source, _)| {
                            if source == holder || adjacent[holder][source] {
                                vec![vec![0; goods]; rows(days, holder, source)]
                            } else {
                                Vec::new()
                            }
                        })
                        .collect()
                })
                .collect(),
            claimants: places
                .iter()
                .enumerate()
                .map(|(holder, _)| {
                    places
                        .iter()
                        .enumerate()
                        .map(|(source, _)| {
                            if source == holder || adjacent[holder][source] {
                                vec![vec![false; goods]; rows(days, holder, source)]
                            } else {
                                Vec::new()
                            }
                        })
                        .collect()
                })
                .collect(),
            wealth,
        };
        for holder in 0..places.len() {
            for good in 0..goods {
                let resident = Self::resident_supply(days, holder, good)?;
                let mut local_claimants: Vec<(usize, u128)> = Vec::new();
                let mut neighbour = 0_u128;
                for source in 0..places.len() {
                    if source != holder && !adjacent[holder][source] {
                        continue;
                    }
                    for pop in 0..rows(days, holder, source) {
                        let eligible = Self::eligible(days, adjacent, holder, source, pop, good);
                        out.claimants[holder][source][pop][good] = eligible;
                        if eligible {
                            let want = days[source].book.position(pop, good).want;
                            if source == holder {
                                local_claimants.push((pop, want));
                            } else {
                                neighbour = neighbour.checked_add(want).ok_or_else(overflow)?;
                            }
                        }
                    }
                }
                let (usable, served) = Self::visitor_side(days, holder, good, &local_claimants);
                let local = local_claimants
                    .iter()
                    .try_fold(0_u128, |sum, (_, want)| sum.checked_add(*want))
                    .ok_or_else(overflow)?;
                let served_want: u128 = local_claimants
                    .iter()
                    .zip(&served)
                    .filter(|(_, served)| **served)
                    .map(|((_, want), _)| *want)
                    .sum();
                if Self::short(resident, usable, local, neighbour, served_want) {
                    out.scarce[holder][good] = true;
                    out.allocate(days, holder, good, resident, false, adjacent)?;
                }
            }
        }
        Ok(out)
    }

    /// What the holder's own pops have of a good to swap: stock every claimant, local or neighbouring, can receive.
    fn resident_supply(days: &[PlaceDay], holder: usize, good: usize) -> Result<u128, DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "supply overflow");
        let mut resident = 0_u128;
        for pop in 0..days[holder].book.pops {
            resident = resident
                .checked_add(days[holder].parts.total(&days[holder].book, pop, good))
                .ok_or_else(overflow)?;
        }
        Ok(resident)
    }

    /// Whether the claimants want more than the stock they can receive: with no neighbour claiming, everything the place has (a visitor's
    /// stock included, as with no neighbours at all); with neighbours, what visitors hold can serve only the local claimants that could
    /// buy it, so it covers no more of the demand than those make.
    fn short(resident: u128, visitor: u128, local: u128, neighbour: u128, served: u128) -> bool {
        if neighbour == 0 {
            local > resident.saturating_add(visitor)
        } else {
            (local + neighbour).saturating_sub(visitor.min(served)) > resident
        }
    }

    fn second_pass(&mut self, days: &[PlaceDay], adjacent: &[Vec<bool>]) -> Result<(), DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "second share overflow");
        for holder in 0..days.len() {
            for good in 0..self.scarce[holder].len() {
                if !self.scarce[holder][good] {
                    continue;
                }
                let resident = Self::resident_supply(days, holder, good)?;
                self.allocate(days, holder, good, resident, true, adjacent)
                    .map_err(|_| overflow())?;
            }
        }
        Ok(())
    }

    /// Divides the stock of a good among the claimants that can still claim it (`second`: those that have no share left) and sets each
    /// claimant's limit. Stock only the local claimants can receive (what visitors hold) goes to them first, in proportion to their
    /// wants, and the stock every claimant can receive is shared over what is left of the wants, the whole units left over going to
    /// the wealthiest first (T44).
    #[expect(
        clippy::too_many_lines,
        reason = "Collecting the claimants of each pool, the visitors' stage and the pops' stage are one allocation, kept together."
    )]
    fn allocate(
        &mut self,
        days: &[PlaceDay],
        holder: usize,
        good: usize,
        resident: u128,
        second: bool,
        adjacent: &[Vec<bool>],
    ) -> Result<(), DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "share overflow");
        // A claimant takes part in redistributing each stock pool on its own (the pops' stock, and the stock waiting visitors hold)
        // when it has none of that pool's allowance left; what it keeps of the other pool counts against its want (11c.4 rule 15).
        let mut claimants: Vec<Claim> = Vec::new();
        // What the neighbouring claimants that can claim want, which decides at the opening whether the holder's stock is one pool or two.
        let mut neighbouring = 0_u128;
        for source in 0..days.len() {
            if source != holder && !adjacent[holder][source] {
                continue;
            }
            for pop in 0..rows(days, holder, source) {
                let kept_resident = self.left[holder][source][pop][good];
                let kept_visitor = if source == holder {
                    self.left_visitor[holder][pop][good]
                } else {
                    0
                };
                // Allowances are set afresh: one with some of a pool's allowance left in the second pass forfeits it and takes no part in
                // that pool's redistribution; one with none left takes part.
                self.left[holder][source][pop][good] = 0;
                if source == holder {
                    self.left_visitor[holder][pop][good] = 0;
                }
                let base = self.claimants[holder][source][pop][good]
                    && (!second || Self::eligible(days, adjacent, holder, source, pop, good));
                let resident = base && (!second || kept_resident == 0);
                let visitor = base && source == holder && (!second || kept_visitor == 0);
                if base && source != holder {
                    neighbouring = neighbouring
                        .checked_add(days[source].book.position(pop, good).want)
                        .ok_or_else(overflow)?;
                }
                if resident || visitor {
                    claimants.push(Claim {
                        source,
                        pop,
                        want: days[source].book.position(pop, good).want,
                        resident,
                        visitor,
                    });
                }
            }
        }
        claimants.sort_by(|a, b| {
            let (av, an) = self.wealth[a.source][a.pop];
            let (bv, bn) = self.wealth[b.source][b.pop];
            (bv / bn)
                .cmp(&(av / an))
                .then_with(|| ((bv % bn) * an).cmp(&((av % an) * bn)))
                .then((a.source, a.pop).cmp(&(b.source, b.pop)))
        });
        // One pool or two is fixed at the opening and kept through both passes, whoever has stopped claiming since.
        let pooled = if second {
            self.pooled[holder][good]
        } else {
            neighbouring == 0
        };
        self.pooled[holder][good] = pooled;
        let mut taken = vec![0_u128; claimants.len()];
        let shared = if pooled {
            // With nobody neighbouring to claim, every stock of the holder, the visitors' included, is the place's like any other.
            let day = &days[holder];
            let visitors = (day.book.pops..day.book.holding.len())
                .try_fold(0_u128, |sum, row| {
                    sum.checked_add(day.parts.total(&day.book, row, good))
                })
                .ok_or_else(overflow)?;
            resident.checked_add(visitors).ok_or_else(overflow)?
        } else {
            // With neighbours, what visitors hold serves only the local claimants that could buy it, and goes to them first, in
            // proportion to their wants.
            let locals: Vec<(usize, u128)> = claimants
                .iter()
                .filter(|claim| claim.source == holder && claim.visitor)
                .map(|claim| (claim.pop, claim.want))
                .collect();
            let (usable, served) = Self::visitor_side(days, holder, good, &locals);
            let mut next_local = 0;
            let mut wants = Vec::with_capacity(claimants.len());
            for claim in &claimants {
                if claim.source == holder && claim.visitor {
                    let reachable = served[next_local];
                    next_local += 1;
                    wants.push(if reachable { claim.want } else { 0 });
                } else {
                    wants.push(0);
                }
            }
            let served_total: u128 = wants.iter().sum();
            taken = Self::split(usable.min(served_total), &wants)?;
            resident
        };
        // The shared stock, over what each still wants of it.
        let wants: Vec<u128> = claimants
            .iter()
            .zip(&taken)
            .map(|(claim, taken)| {
                if claim.resident {
                    claim.want.saturating_sub(*taken)
                } else {
                    0
                }
            })
            .collect();
        let rest = Self::split(shared, &wants)?;
        for ((claim, first), second_share) in claimants.iter().zip(&taken).zip(&rest) {
            if claim.resident {
                self.left[holder][claim.source][claim.pop][good] = *second_share;
            }
            if claim.source == holder && claim.visitor {
                self.left_visitor[holder][claim.pop][good] = *first;
            }
        }
        Ok(())
    }

    /// `supply` over `wants` in proportion, each share rounded down and no more than its want, and the whole units left over one
    /// each, in the order the wants are listed (the wealthiest first), to those still short of their want.
    fn split(supply: u128, wants: &[u128]) -> Result<Vec<u128>, DataError> {
        let overflow = || missing_data("swap.shares".to_owned(), "share overflow");
        let demand = wants
            .iter()
            .try_fold(0_u128, |sum, want| sum.checked_add(*want))
            .ok_or_else(overflow)?;
        if supply >= demand {
            return Ok(wants.to_vec());
        }
        let mut shares = Vec::with_capacity(wants.len());
        for want in wants {
            shares.push(mul_div_floor(supply, *want, demand).ok_or_else(overflow)?);
        }
        let mut remain = supply.saturating_sub(shares.iter().sum::<u128>());
        for (share, want) in shares.iter_mut().zip(wants) {
            if remain == 0 {
                break;
            }
            if *share < *want {
                *share += 1;
                remain -= 1;
            }
        }
        Ok(shares)
    }
}

/// One swap: the starter's pop, the partner's pop, what the starter gives and what it receives.
#[derive(Clone, Copy)]
struct Trade {
    starter: usize,
    partner: usize,
    give_good: usize,
    give_units: u64,
    get_good: usize,
    get_units: u64,
    starter_source: usize,
    partner_source: usize,
    /// The building whose herd sold the animal the starter gives, which the starter's receipt goes to instead of its own store.
    get_to_building: Option<usize>,
    /// The building whose herd sold the animal the partner gives, which the partner's receipt goes to instead of its own store.
    give_to_building: Option<usize>,
}

pub(crate) struct Exchange<'a> {
    pub(crate) rules: &'a Rules,
    pub(crate) estate_locks: Option<&'a crate::contracts::PlaceEstateLocks>,
    /// The place's storehouse, where it has one: a pop's goods given leave its account there after its store.
    pub(crate) house: Option<usize>,
}

impl Exchange<'_> {
    fn people(place: &PlaceState, pop_index: usize) -> Result<u64, DataError> {
        let pop = &place.pops[pop_index];
        pop.workers
            .checked_add(pop.dependents)
            .ok_or_else(|| missing_data("swap.pop.size".to_owned(), "population size overflow"))
    }

    /// The units of a good a pop's own store can take as it stands (rule 13): what the good's limit leaves, and what the store's free
    /// volume holds. A store at its limit, full or over its volume takes none.
    fn room(&self, place: &PlaceState, pop: usize, good_index: usize) -> Result<u128, DataError> {
        // What the pop's jobs lack goes straight into their stockpiles, past the store, so it is room beyond the store's own (r5 3.4).
        Ok(self
            .store_room(place, pop, good_index)?
            .saturating_add(u128::from(trade::lack_of(place, pop, good_index))))
    }

    /// The units of a good a pop's own store can take as it stands.
    fn store_room(
        &self,
        place: &PlaceState,
        pop: usize,
        good_index: usize,
    ) -> Result<u128, DataError> {
        if self.live(good_index).is_some() {
            // An animal never enters a store (its limit is zero); it joins a herd, and the want bounds what comes.
            return Ok(u128::MAX);
        }
        let people = Self::people(place, pop)?;
        let stock = &place.pops[pop].stock;
        let (good_cap, capacity) = pop_store_limits(self.rules, people, good_index)?;
        let by_limit = u128::from(good_cap.saturating_sub(stock[good_index]));
        if self.rules.goods[good_index].stacked_outside {
            return Ok(by_limit);
        }
        let volume = u128::from(self.rules.goods[good_index].volume_ml);
        // A store that is full or over its volume takes nothing, a good that takes no room included (rule 13).
        let free = capacity.saturating_sub(volume_used(self.rules, stock, None)?);
        if free == 0 {
            return Ok(0);
        }
        if volume == 0 {
            return Ok(by_limit);
        }
        Ok(by_limit.min(free / volume))
    }

    fn funded_route(
        &self,
        place: &PlaceState,
        book: &Book,
        pop: usize,
        good: usize,
        limit: u128,
        to_building: Option<usize>,
    ) -> Result<Option<crate::budget::Route>, DataError> {
        let Some(rows) = book.funded.as_ref().and_then(|rows| rows.get(pop)) else {
            return Ok(None);
        };
        let room = if let Some(building) = to_building {
            self.building_room(place, building, good)?
        } else {
            self.store_room(place, pop, good)?
        };
        let data = &self.rules.goods[good];
        let mut input_rooms = Vec::new();
        for row in rows {
            if let crate::budget::Destination::BuildingInput {
                building,
                good: wanted,
            } = row.destination
                && wanted == good
            {
                if input_rooms.is_empty() {
                    input_rooms.resize(place.buildings.len(), 0);
                }
                let room = input_rooms
                    .get_mut(building)
                    .ok_or_else(|| missing_data("swap.route".into(), "unknown input building"))?;
                *room = self.building_room(place, building, good)?;
            }
        }
        let route = crate::budget::route(
            rows,
            good,
            (
                data.category_supplied("fuel", 1),
                u128::from(data.clothing_person_days) * 10,
            ),
            data.base_price,
            limit,
            room,
            to_building.is_some(),
            book.fuel_round,
            |destination| match destination {
                crate::budget::Destination::Job { job, good, species } => {
                    place.trade.jobs.get(job).map_or(0, |job| {
                        u128::from(
                            species
                                .map_or_else(|| job.lack(good), |species| job.animal_lack(species)),
                        )
                    })
                }
                crate::budget::Destination::Herd { .. } => u128::MAX,
                crate::budget::Destination::BuildingInput { building, .. } => input_rooms[building],
                _ => 0,
            },
        )?;
        Ok(Some(route))
    }

    fn ensure_route(route: Option<&crate::budget::Route>, units: u64) -> Result<(), DataError> {
        if route.is_some_and(|route| route.units != u128::from(units)) {
            return Err(missing_data(
                "swap.route".into(),
                "funded route is shorter than the swap",
            ));
        }
        Ok(())
    }

    fn funded_room(
        &self,
        place: &PlaceState,
        book: &Book,
        pop: usize,
        good: usize,
        building: Option<usize>,
    ) -> Result<u128, DataError> {
        if let Some(route) = self.funded_route(place, book, pop, good, u128::MAX, building)? {
            return Ok(route.units);
        }
        if let Some(building) = building {
            self.building_room(place, building, good)
        } else {
            self.room(place, pop, good)
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The fixed route names the book, place, receipt and destination together."
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "The funded receipt keeps its routing and fleece transfer together"
    )]
    fn receive_funded(
        &self,
        place: &mut PlaceState,
        book: &mut Book,
        herds: &mut HerdWants,
        pop: usize,
        good: usize,
        units: u64,
        fleece: u64,
        to_building: Option<usize>,
        route: Option<crate::budget::Route>,
    ) -> Result<RoutedReceipt, DataError> {
        let Some(route) = route else {
            return self
                .receive(place, herds, pop, good, units, fleece, to_building)
                .map(|job| RoutedReceipt {
                    job,
                    building_input: 0,
                });
        };
        if self.live(good).is_none() && fleece != 0 {
            return Err(missing_data(
                "swap.fleece".into(),
                "fleece accompanies a non-animal good",
            ));
        }
        if route.units != u128::from(units) {
            return Err(missing_data(
                "swap.route".into(),
                "funded route is shorter than the swap",
            ));
        }
        let mut routed = RoutedReceipt::default();
        let mut remaining_heads = units;
        let mut remaining_fleece = fleece;
        for (destination, amount) in route.deliveries {
            let amount = u64::try_from(amount)
                .map_err(|_| missing_data("swap.route".into(), "receipt exceeds u64"))?;
            let carried = if self.live(good).is_some() {
                let carried = crate::herd::fleece_share(remaining_fleece, remaining_heads, amount)?;
                remaining_heads -= amount;
                remaining_fleece -= carried;
                carried
            } else {
                0
            };
            match destination {
                crate::budget::Destination::Fuel
                | crate::budget::Destination::ComfortFuel
                | crate::budget::Destination::Clothing
                | crate::budget::Destination::Household(_) => {
                    if carried != 0 {
                        return Err(missing_data(
                            "swap.fleece".into(),
                            "live animal routed to a household store",
                        ));
                    }
                    let rejected = if let Some(building) = to_building {
                        receive_building(self.rules, &mut place.buildings[building], good, amount)?
                    } else {
                        receive_pop(self.rules, &mut place.pops[pop], good, amount)?
                    };
                    if rejected != 0 {
                        return Err(missing_data("swap.route".into(), "destination lost room"));
                    }
                    if destination == crate::budget::Destination::ComfortFuel
                        && to_building.is_none()
                    {
                        let heat =
                            self.rules.goods[good].category_supplied("fuel", u128::from(amount));
                        let heat = u64::try_from(heat).map_err(|_| {
                            missing_data("swap.route".into(), "comfort receipt overflow")
                        })?;
                        let balance = &mut place.pops[pop].consumption.comfort_milli;
                        *balance = balance.checked_add(heat).ok_or_else(|| {
                            missing_data("swap.route".into(), "comfort balance overflow")
                        })?;
                    }
                }
                crate::budget::Destination::Job { job, good, species } => {
                    let job = &mut place.trade.jobs[job];
                    if let Some(species) = species {
                        if carried > 0 {
                            let name = &self.rules.herd_species[species].animal;
                            let total = job.fleece.entry(name.clone()).or_default();
                            *total = total.checked_add(carried).ok_or_else(|| {
                                missing_data("swap.fleece".into(), "fleece overflow")
                            })?;
                        }
                        job.animals[species] =
                            job.animals[species].checked_add(amount).ok_or_else(|| {
                                missing_data("swap.route".into(), "job animals overflow")
                            })?;
                    } else {
                        job.stock[good] = job.stock[good].checked_add(amount).ok_or_else(|| {
                            missing_data("swap.route".into(), "job stock overflow")
                        })?;
                        routed.job = routed.job.checked_add(amount).ok_or_else(|| {
                            missing_data("swap.route".into(), "job receipts overflow")
                        })?;
                    }
                }
                crate::budget::Destination::BuildingInput { building, good } => {
                    if carried != 0 {
                        return Err(missing_data(
                            "swap.route".into(),
                            "animal routed to building input",
                        ));
                    }
                    let rejected =
                        receive_building(self.rules, &mut place.buildings[building], good, amount)?;
                    if rejected != 0 {
                        return Err(missing_data("swap.route".into(), "destination lost room"));
                    }
                    // Funded live-animal receipts are never added to the personal book.
                    if self.live(good).is_none() {
                        routed.building_input =
                            routed.building_input.checked_add(amount).ok_or_else(|| {
                                missing_data("swap.route".into(), "building receipts overflow")
                            })?;
                    }
                }
                crate::budget::Destination::Herd {
                    building, species, ..
                } => {
                    if carried > 0 {
                        let name = &self.rules.herd_species[species].animal;
                        let total = place.buildings[building]
                            .recipe_state
                            .fleece
                            .entry(name.clone())
                            .or_default();
                        *total = total
                            .checked_add(carried)
                            .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                    }
                    place.buildings[building].herds[species] = place.buildings[building].herds
                        [species]
                        .checked_add(amount)
                        .ok_or_else(|| missing_data("swap.route".into(), "herd overflow"))?;
                    herds[building][pop][species] = herds[building][pop][species]
                        .checked_sub(amount)
                        .ok_or_else(|| missing_data("swap.route".into(), "herd want underflow"))?;
                }
            }
        }
        if self.live(good).is_some() && (remaining_heads != 0 || remaining_fleece != 0) {
            return Err(missing_data(
                "swap.fleece".into(),
                "animal route did not deliver the whole hold",
            ));
        }
        book.funded.as_mut().expect("funded route has a book")[pop] = route.rows;
        Ok(routed)
    }

    /// The herd species a good is the live animal of.
    fn live(&self, good_index: usize) -> Option<usize> {
        let id = &self.rules.goods.get(good_index)?.id;
        self.rules
            .herd_species
            .iter()
            .position(|species| species.animal == *id)
    }

    /// The units of a good a building's own stock can take as it stands, for a payment into its communal account (CK-430). A
    /// storehouse is never a herd's building and takes none.
    fn building_room(
        &self,
        place: &PlaceState,
        building: usize,
        good_index: usize,
    ) -> Result<u128, DataError> {
        let building = &place.buildings[building];
        if building.storehouse_accounts.is_some() {
            return Ok(0);
        }
        let room = room_by_cap_and_volume(
            self.rules,
            &building.stock,
            good_index,
            building_good_cap(self.rules, building, good_index)?,
            receipt_capacity_ml(self.rules, building)?,
            None,
            u64::MAX,
        )?;
        Ok(u128::from(room))
    }

    /// Takes `units` of a good from a pop: its store first, then its storehouse account (rule 13).
    fn pay(
        &self,
        place: &mut PlaceState,
        pop: usize,
        good_index: usize,
        units: u64,
    ) -> Result<(), DataError> {
        let stock = place.pops[pop].stock[good_index];
        let available = self
            .estate_locks
            .map_or(Some(stock), |locks| {
                locks.personal_available(pop, good_index, stock)
            })
            .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))?;
        let from_store = available.min(units);
        let from_account = units - from_store;
        if from_account > 0 {
            let short = || missing_data("swap.pair".to_owned(), "a pop gives more than it holds");
            let house = self.house.ok_or_else(short)?;
            let building = &mut place.buildings[house];
            let held = building
                .storehouse_accounts
                .as_mut()
                .and_then(|accounts| accounts.pops.get_mut(pop))
                .and_then(|account| account.get_mut(good_index))
                .ok_or_else(short)?;
            let available = self
                .estate_locks
                .map_or(Some(*held), |locks| {
                    locks.account_available(house, pop, good_index, *held)
                })
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid account lock"))?;
            if available < from_account {
                return Err(short());
            }
            *held -= from_account;
            building.stock[good_index] -= from_account;
        }
        place.pops[pop].stock[good_index] -= from_store;
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Each source and its estate lock are debited in one path."
    )]
    fn pay_source(
        &self,
        place: &mut PlaceState,
        source: usize,
        pop: usize,
        good: usize,
        units: u64,
    ) -> Result<u64, DataError> {
        if let Some(species) = self.live(good) {
            let name = &self.rules.herd_species[species].animal;
            let mut fleece = 0_u64;
            if source == 0 {
                // An animal the pop's given-up jobs have on offer, the oldest job's first (11b.1).
                let mut left = units;
                for job in &mut place.trade.jobs {
                    let taken = if job.given_up.is_some() && job.pop as usize == pop {
                        job.animals[species].min(left)
                    } else {
                        0
                    };
                    if taken > 0 {
                        if let Some(total) = job.fleece.get_mut(name) {
                            let carried =
                                crate::herd::fleece_share(*total, job.animals[species], taken)?;
                            *total -= carried;
                            fleece = fleece.checked_add(carried).ok_or_else(|| {
                                missing_data("swap.fleece".into(), "fleece overflow")
                            })?;
                        }
                        job.animals[species] -= taken;
                    }
                    left -= taken;
                }
                if left != 0 {
                    return Err(missing_data(
                        "swap.pair".to_owned(),
                        "a pop offers an animal no given-up job holds",
                    ));
                }
                return Ok(fleece);
            }
            // An animal given leaves its herd, which only a building holds; the herd keeps the head count.
            let building = source
                .checked_sub(1)
                .and_then(|building| place.buildings.get_mut(building))
                .ok_or_else(|| {
                    missing_data(
                        "swap.pair".to_owned(),
                        "a pop gives an animal it has no herd for",
                    )
                })?;
            let heads = *building
                .herds
                .get(species)
                .ok_or_else(|| missing_data("swap.parts".into(), "missing herd"))?;
            let available = self
                .estate_locks
                .map_or(Some(heads), |locks| {
                    locks.building_available(
                        source - 1,
                        crate::contracts::Resource::Herd(u32::try_from(species).ok()?),
                        heads,
                    )
                })
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid herd lock"))?;
            if units > available {
                return Err(missing_data(
                    "swap.estate".into(),
                    "held herd cannot be spent",
                ));
            }
            if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                fleece = crate::herd::fleece_share(*total, heads, units)?;
                *total -= fleece;
            }
            building.herds[species] = heads.checked_sub(units).ok_or_else(|| {
                missing_data("swap.parts".to_owned(), "herd head count underflow")
            })?;
            return Ok(fleece);
        }
        if source == 0 {
            self.pay(place, pop, good, units)?;
            return Ok(0);
        }
        let building = &mut place.buildings[source - 1];
        let held = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock[good], |accounts| accounts.communal[good]);
        let available = self
            .estate_locks
            .map_or(Some(held), |locks| {
                locks.building_available(
                    source - 1,
                    crate::contracts::Resource::Good(u32::try_from(good).ok()?),
                    held,
                )
            })
            .ok_or_else(|| missing_data("swap.estate".into(), "invalid building lock"))?;
        if units > available {
            return Err(missing_data(
                "swap.estate".into(),
                "held goods cannot be spent",
            ));
        }
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal[good] = accounts.communal[good]
                .checked_sub(units)
                .ok_or_else(|| missing_data("swap.parts".to_owned(), "communal stock underflow"))?;
        }
        building.stock[good] = building.stock[good]
            .checked_sub(units)
            .ok_or_else(|| missing_data("swap.parts".to_owned(), "building stock underflow"))?;
        Ok(0)
    }

    /// Makes a swap: both loads leave their pops, and what each pop receives goes into its own store and nowhere else (rule 13).
    fn apply(
        &self,
        place: &mut PlaceState,
        book: &mut Book,
        herds: &mut HerdWants,
        trade: Trade,
    ) -> Result<[RoutedReceipt; 2], DataError> {
        let starter_route = self.funded_route(
            place,
            book,
            trade.starter,
            trade.get_good,
            u128::from(trade.get_units),
            trade.get_to_building,
        )?;
        let partner_route = self.funded_route(
            place,
            book,
            trade.partner,
            trade.give_good,
            u128::from(trade.give_units),
            trade.give_to_building,
        )?;
        Self::ensure_route(starter_route.as_ref(), trade.get_units)?;
        Self::ensure_route(partner_route.as_ref(), trade.give_units)?;
        let starter_fleece = self.pay_source(
            place,
            trade.starter_source,
            trade.starter,
            trade.give_good,
            trade.give_units,
        )?;
        let partner_fleece = self.pay_source(
            place,
            trade.partner_source,
            trade.partner,
            trade.get_good,
            trade.get_units,
        )?;
        let starter = self.receive_funded(
            place,
            book,
            herds,
            trade.starter,
            trade.get_good,
            trade.get_units,
            partner_fleece,
            trade.get_to_building,
            starter_route,
        )?;
        let partner = self.receive_funded(
            place,
            book,
            herds,
            trade.partner,
            trade.give_good,
            trade.give_units,
            starter_fleece,
            trade.give_to_building,
            partner_route,
        )?;
        Ok([starter, partner])
    }

    /// Receives one side of a trade at that side's place. What the pop gets for its jobs goes straight to the oldest job that lacks it
    /// (r5 3.4), past its store; the rest goes to the store. Returns the units that went to jobs.
    #[expect(
        clippy::too_many_arguments,
        reason = "The receipt carries its destination and proportional fleece together"
    )]
    fn receive(
        &self,
        place: &mut PlaceState,
        herds: &mut HerdWants,
        pop: usize,
        good: usize,
        units: u64,
        fleece: u64,
        to_building: Option<usize>,
    ) -> Result<u64, DataError> {
        if let Some(species) = self.live(good) {
            Self::receive_head(self.rules, place, herds, pop, species, units, fleece)?;
            return Ok(0);
        }
        if fleece != 0 {
            return Err(missing_data(
                "swap.fleece".into(),
                "fleece accompanies a non-animal good",
            ));
        }
        let mut delivered = 0;
        let unaccepted = if let Some(building) = to_building {
            receive_building(self.rules, &mut place.buildings[building], good, units)?
        } else {
            delivered = trade::deliver_good(place, pop, good, units);
            receive_pop(self.rules, &mut place.pops[pop], good, units - delivered)?
        };
        if unaccepted != 0 {
            return Err(missing_data(
                "swap.pair".to_owned(),
                "an allowed pair no longer has room",
            ));
        }
        Ok(delivered)
    }

    /// Adds `units` animals of a species that a pop received to the herds it wants them for: the first herd, in the buildings' order,
    /// where the pop's want is not spent (11b.1). A head is never lost or duplicated, and no herd goes past its standard level.
    fn receive_head(
        rules: &Rules,
        place: &mut PlaceState,
        herds: &mut HerdWants,
        pop: usize,
        species: usize,
        units: u64,
        mut fleece: u64,
    ) -> Result<(), DataError> {
        // A head goes first to the trader's oldest job that still lacks the species (11b.1 rule 1).
        let mut left = units;
        let name = &rules.herd_species[species].animal;
        for job in &mut place.trade.jobs {
            let taken = job.animal_lack(species).min(left);
            if job.pop as usize == pop && taken > 0 {
                let carried = crate::herd::fleece_share(fleece, left, taken)?;
                fleece -= carried;
                let total = job.fleece.entry(name.clone()).or_default();
                *total = total
                    .checked_add(carried)
                    .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                job.animals[species] += taken;
                left -= taken;
            }
        }
        for (building, wants) in place.buildings.iter_mut().zip(herds.iter_mut()) {
            if left == 0 {
                break;
            }
            let taken = wants[pop][species].min(left);
            if taken == 0 {
                continue;
            }
            let carried = crate::herd::fleece_share(fleece, left, taken)?;
            fleece -= carried;
            let total = building
                .recipe_state
                .fleece
                .entry(name.clone())
                .or_default();
            *total = total
                .checked_add(carried)
                .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
            let herd = building.herds.get_mut(species).ok_or_else(|| {
                missing_data("swap.pair".to_owned(), "a want has no herd to receive it")
            })?;
            *herd = herd
                .checked_add(taken)
                .ok_or_else(|| missing_data("herds".to_owned(), "herd count overflow"))?;
            wants[pop][species] -= taken;
            left -= taken;
        }
        if left != 0 {
            return Err(missing_data(
                "swap.pair".to_owned(),
                "an animal arrived that no job or herd of the pop wants",
            ));
        }
        Ok(())
    }
}

/// The prices and volumes of the two goods of a pair.
#[derive(Clone, Copy)]
struct Prices {
    give_price: u128,
    get_price: u128,
    give_volume: u128,
    get_volume: u128,
}

impl Prices {
    /// The fewest units given that are worth `get_units` received.
    fn least_payment(&self, get_units: u128) -> Option<u128> {
        Some(
            get_units
                .checked_mul(self.get_price)?
                .div_ceil(self.give_price)
                .max(1),
        )
    }

    /// Whether the starter's rounding loss on `give_units` given for `get_units` received is within `limit_pm` of what it gives
    /// (rule 10), the pair being worth at least what it receives.
    fn within_loss(&self, give_units: u128, get_units: u128, limit_pm: u128) -> Option<bool> {
        let given = give_units.checked_mul(self.give_price)?;
        let got = get_units.checked_mul(self.get_price)?;
        Some(given >= got && (given - got).checked_mul(1000)? <= limit_pm.checked_mul(given)?)
    }
}

/// The most units the starter can receive that pass spare and want, room and capacity, each paid for with the fewest units worth
/// it, or `None`: every one of those tests only gets harder as the receipt grows, so it is found by halving.
fn largest_receipt(
    prices: &Prices,
    most_get: u128,
    most_give: u128,
    capacity_left: u128,
) -> Option<u128> {
    let fits = |get_units: u128| -> bool {
        let Some(least) = prices.least_payment(get_units) else {
            return false;
        };
        least <= most_give
            && get_units
                .checked_mul(prices.get_volume)
                .zip(least.checked_mul(prices.give_volume))
                .and_then(|(get_load, give_load)| get_load.checked_add(give_load))
                .is_some_and(|load| load <= capacity_left)
    };
    if !fits(1) {
        return None;
    }
    let (mut low, mut high) = (1_u128, most_get);
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if fits(middle) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Some(low)
}

const fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

/// The pair of rule 11 for one starter, partner and two goods, or `None`: of the allowed pairs the one that receives the most
/// units, of those the one that gives the fewest. Found in a bounded number of steps, for any amounts.
///
/// The most receipt that passes everything but the loss is found by halving. If its least payment passes the loss, that is the swap.
/// Otherwise that payment is small (a payment of at least `1,000 / limit` always passes), so the payments below it are tried, largest
/// first, each with the most it is worth, and the first that passes gives the receipt. A limit of nothing admits only pairs of equal
/// worth, the multiples of one smallest pair.
#[cfg(test)]
pub(crate) fn best_pair(
    exchange: &Exchange<'_>,
    place: &PlaceState,
    book: &Book,
    [starter, partner]: [usize; 2],
    [give_good, get_good]: [usize; 2],
    capacity_left: u128,
) -> Result<Option<(u64, u64)>, DataError> {
    best_pair_capped(
        exchange,
        place,
        book,
        [starter, partner],
        [give_good, get_good],
        capacity_left,
        [
            book.position(starter, give_good).spare,
            book.position(partner, get_good).spare,
            u128::MAX,
            u128::MAX,
        ],
    )
}

#[cfg(test)]
pub(crate) fn best_pair_capped(
    exchange: &Exchange<'_>,
    place: &PlaceState,
    book: &Book,
    pops: [usize; 2],
    goods: [usize; 2],
    capacity_left: u128,
    limits: [u128; 4],
) -> Result<Option<(u64, u64)>, DataError> {
    best_pair_rooms(
        exchange,
        place,
        book,
        pops,
        goods,
        capacity_left,
        limits,
        [None, None],
    )
}

/// [`best_pair_capped`] where a receipt that goes to a herd's building and not to a pop's store has that building's room in
/// `rooms`: the starter's for the good it gets, then the partner's for the good it is given.
#[expect(
    clippy::too_many_arguments,
    reason = "The pair is fixed by both pops, both goods, the starter's capacity, four ceilings and two receipt rooms."
)]
fn best_pair_rooms(
    exchange: &Exchange<'_>,
    place: &PlaceState,
    book: &Book,
    [starter, partner]: [usize; 2],
    [give_good, get_good]: [usize; 2],
    capacity_left: u128,
    [give_stock, get_stock, give_limit, get_limit]: [u128; 4],
    [get_building, give_building]: [Option<usize>; 2],
) -> Result<Option<(u64, u64)>, DataError> {
    let rules = exchange.rules;
    let prices = Prices {
        give_price: u128::from(place.prices_milli[give_good]),
        get_price: u128::from(place.prices_milli[get_good]),
        give_volume: u128::from(rules.goods[give_good].volume_ml),
        get_volume: u128::from(rules.goods[get_good].volume_ml),
    };
    let most_get = book
        .position(starter, get_good)
        .want
        .min(get_stock)
        .min(get_limit)
        .min(exchange.funded_room(place, book, starter, get_good, get_building)?);
    let most_give = give_stock
        .min(give_limit)
        .min(book.position(partner, give_good).want)
        .min(exchange.funded_room(place, book, partner, give_good, give_building)?);
    size_pair(
        prices,
        most_get,
        most_give,
        capacity_left,
        rules.swap_loss_limit_pm,
    )
}

/// Sizes a trade after each side's own want, available stock and receipt room have been checked.
fn size_pair(
    prices: Prices,
    most_get: u128,
    most_give: u128,
    capacity_left: u128,
    loss_limit_pm: u16,
) -> Result<Option<(u64, u64)>, DataError> {
    if most_get == 0 || most_give == 0 || prices.give_price == 0 || prices.get_price == 0 {
        return Ok(None);
    }
    let overflow = || missing_data("swap.pair".to_owned(), "pair value overflow");
    let limit = u128::from(loss_limit_pm);
    let narrow = |units: u128| u64::try_from(units).map_err(|_| overflow());
    if limit == 0 {
        // Pairs of equal worth are the whole multiples of the two prices, each divided by their greatest common divisor.
        let divisor = gcd(prices.give_price, prices.get_price);
        let (give_unit, get_unit) = (prices.get_price / divisor, prices.give_price / divisor);
        let load = give_unit
            .checked_mul(prices.give_volume)
            .zip(get_unit.checked_mul(prices.get_volume))
            .and_then(|(give_load, get_load)| give_load.checked_add(get_load))
            .ok_or_else(overflow)?;
        let mut multiples = (most_get / get_unit).min(most_give / give_unit);
        if let Some(by_capacity) = capacity_left.checked_div(load) {
            multiples = multiples.min(by_capacity);
        }
        if multiples == 0 {
            return Ok(None);
        }
        return Ok(Some((
            narrow(multiples * give_unit)?,
            narrow(multiples * get_unit)?,
        )));
    }
    let Some(get_units) = largest_receipt(&prices, most_get, most_give, capacity_left) else {
        return Ok(None);
    };
    let give_units = prices.least_payment(get_units).ok_or_else(overflow)?;
    if prices
        .within_loss(give_units, get_units, limit)
        .ok_or_else(overflow)?
    {
        return Ok(Some((narrow(give_units)?, narrow(get_units)?)));
    }
    // A payment under `1,000 / limit` units: at most 999 are tried, largest first.
    for payment in (1..give_units).rev() {
        let receipt = payment
            .checked_mul(prices.give_price)
            .ok_or_else(overflow)?
            / prices.get_price;
        if receipt == 0 {
            break;
        }
        if prices
            .within_loss(payment, receipt, limit)
            .ok_or_else(overflow)?
        {
            let fewest = prices.least_payment(receipt).ok_or_else(overflow)?;
            return Ok(Some((narrow(fewest)?, narrow(receipt)?)));
        }
    }
    Ok(None)
}

/// An expedition waiting at its destination for the noon's exchange, with what it has traded so far (CK-432, r5 3.6 and 3.7).
#[derive(Clone)]
pub(crate) struct Visit {
    /// The home place's index, which the expedition returns to.
    pub(crate) home: usize,
    /// The expedition itself.
    pub(crate) expedition: Expedition,
    /// What it still has to trade, in rules order: its cargo less what it has given.
    cargo: Vec<u64>,
    /// Fleece on unsold live cargo.
    cargo_fleece: BTreeMap<String, u64>,
    /// What it has traded for so far, in rules order, which is what it will bring home.
    received: Vec<u64>,
    /// Fleece on animals acquired by this visit.
    received_fleece: BTreeMap<String, u64>,
    /// What its pop holds at home and it holds aboard, by good, for its wealth at this place's prices.
    holds: Vec<u128>,
    /// The people of its pop at home, for its wealth for each of them.
    people: u64,
}

/// The most units, up to `most`, for which `fits` holds, where `fits` is not known to hold below the largest amount that does: a
/// first-fit assignment can take three units of a good and refuse two, and the amounts that fit can be runs with gaps between them
/// (11c.2 rule 5 makes the placement depend on the amounts). So the amounts are tried from `most` down, one by one, until one fits:
/// the first to do so is the largest, exactly. No plan holds more than [`crate::expedition::MOST_UNITS`] of a good, which bounds the
/// amounts tried; `most` above it is brought down to it.
pub(crate) fn max_fitting(most: u128, fits: &dyn Fn(u128) -> bool) -> u128 {
    let most = most.min(u128::from(crate::expedition::MOST_UNITS));
    let mut units = most;
    loop {
        if fits(units) {
            return units;
        }
        match units.checked_sub(1) {
            Some(less) => units = less,
            None => return 0,
        }
    }
}

/// The most units of a good any assignment of the expedition could carry, found from what an assignment must give each unit: a unit of
/// a good takes its weight and its space in some carrier, so the units cannot outweigh or outspace all the carriers together (each
/// limit counted only where the good has that size); a live animal driven on land takes none of that but needs its share of a drover.
/// This is a true upper bound for the search, never a guess: it keeps [`max_fitting`] to the amounts that could fit.
fn capacity_bound(rules: &Rules, expedition: &Expedition, good: usize) -> u128 {
    let (weight, space) = (
        u128::from(rules.goods[good].weight_g),
        u128::from(rules.goods[good].volume_ml),
    );
    let people = u128::from(expedition.people());
    let (mut weight_room, mut space_room) = (
        people * u128::from(rules.expedition.pack_g),
        people * u128::from(rules.expedition.pack_ml),
    );
    for vehicle in &expedition.vehicles {
        if let Some(kind) = rules.vehicles.get(vehicle.kind as usize) {
            weight_room += u128::from(kind.carries_g);
            space_room += u128::from(kind.carries_ml);
        }
    }
    let by = |room: u128, each: u128| room.checked_div(each);
    if crate::expedition::species_of(rules, good).is_some() {
        // On land it walks, one drover for each `animals_per_drover` of the people; on water it is carried by its weight.
        let driven = people * u128::from(rules.expedition.animals_per_drover);
        return driven.max(by(weight_room, weight).unwrap_or(u128::MAX));
    }
    match (by(weight_room, weight), by(space_room, space)) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => u128::MAX,
    }
}

impl Visit {
    /// A visitor made of an expedition of the pop `expedition.trader` of `home_place` (the place at index `home`): what it has to trade is
    /// its cargo, what it holds for its wealth is its pop's holding and what it carries (T45).
    pub(crate) fn new(
        rules: &Rules,
        home_place: &PlaceState,
        home: usize,
        expedition: Expedition,
    ) -> Result<Self, DataError> {
        let trader = expedition.trader as usize;
        let people = {
            let pop = &home_place.pops[trader];
            pop.workers.checked_add(pop.dependents).ok_or_else(|| {
                missing_data("swap.pop.size".to_owned(), "population size overflow")
            })?
        };
        let mut holds = Vec::with_capacity(rules.goods.len());
        for good in 0..rules.goods.len() {
            holds.push(
                pop_market_holding(home_place, trader, good)?
                    .saturating_add(u128::from(expedition.cargo[good]))
                    .saturating_add(u128::from(expedition.supplies[good])),
            );
        }
        let cargo = expedition.cargo.clone();
        let cargo_fleece = expedition.fleece.clone();
        Ok(Self {
            home,
            expedition,
            cargo,
            cargo_fleece,
            received: vec![0; rules.goods.len()],
            received_fleece: BTreeMap::new(),
            holds,
            people,
        })
    }

    /// Whether it can bring home `units` more of a good beside what it has traded for: the units and what it holds from the trade, with
    /// the supplies, must still assign on every leg home (11b.3 rule 9). Unsold cargo gives way and is not counted (r5 3.6).
    fn fits(&self, rules: &Rules, good: usize, units: u128) -> bool {
        let Ok(units) = u64::try_from(units) else {
            return false;
        };
        let mut load = self.received.clone();
        let Some(total) = load[good].checked_add(units) else {
            return false;
        };
        load[good] = total;
        self.expedition.assigns_home(rules, &load)
    }

    /// The most units of a good it can still take in, up to `most`.
    fn room(&self, rules: &Rules, good: usize, most: u128) -> u128 {
        let bound = capacity_bound(rules, &self.expedition, good);
        max_fitting(most.min(bound), &|units| self.fits(rules, good, units))
    }
}

/// The two sides of a swap between a waiting expedition and a pop: what the visitor receives from the pop and what it gives it.
struct VisitPair {
    visitor: usize,
    resident: usize,
    /// The source of the good the pop gives: its own store (0) or one of the buildings' spare stock (the building's number plus one).
    resident_source: usize,
    visitor_gets: usize,
    visitor_gives: usize,
}

/// The exchange's opening positions and remaining capacity persist through all of its phases.
struct PlaceDay {
    estate_locks: crate::contracts::PlaceEstateLocks,
    order: Vec<usize>,
    book: Book,
    parts: BuildingParts,
    shares: Shares,
    herds: HerdWants,
    capacity: Vec<u128>,
    /// Whether each pop owns a building that gives a day's capacity: a pop that owns none has no turn (r5 3.7), though one whose
    /// capacity is used up still tries the waiting expeditions, which spend none (T30).
    owns: Vec<bool>,
    /// The expeditions waiting at the place for this noon, in the order they arrived (CK-432).
    visitors: Vec<Visit>,
}

impl PlaceDay {
    fn fuel_want_order(&self, rules: &Rules) -> Vec<usize> {
        let mut order = self.order.clone();
        order.extend(
            self.order
                .iter()
                .copied()
                .filter(|&good| rules.goods[good].category_supplied("fuel", 1) > 0),
        );
        order
    }

    #[cfg(test)]
    fn new_with(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<Visit>,
    ) -> Result<Self, DataError> {
        Self::new_with_taste(rules, place, opening, visitors, None)
    }

    #[cfg(test)]
    fn new_with_taste(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<Visit>,
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        Self::new_with_locks(
            rules,
            place,
            opening,
            visitors,
            taste,
            crate::contracts::PlaceEstateLocks::default(),
        )
    }

    fn new_with_locks(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<Visit>,
        taste: Option<&crate::TasteSnapshot<'_>>,
        estate_locks: crate::contracts::PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        if place.prices_milli.len() != rules.goods.len() || opening.len() != rules.goods.len() {
            return Err(missing_data(
                format!("places.{}.prices", place.id),
                "saved price dimensions do not match goods",
            ));
        }
        let capacity = market_capacities(rules, place)?;
        let view = if estate_locks.is_empty() {
            None
        } else {
            Some(
                estate_locks
                    .supply_view(place)
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?,
            )
        };
        let supply = view.as_ref().unwrap_or(place);
        let book = Book::new_with_views(
            rules,
            place,
            supply,
            opening,
            &visitors,
            taste,
            Some(&estate_locks),
        )?;
        let parts = BuildingParts::new_with(rules, supply, opening, visitors.len())?;
        let shares = Shares::new_with(&book, &parts, supply, &visitors)?;
        Ok(Self {
            estate_locks,
            order: want_order_at_prices(rules, &place.prices_milli, opening),
            book,
            parts,
            shares,
            herds: herd_wants(rules, place)?,
            owns: capacity.iter().map(|ml| *ml > 0).collect(),
            capacity,
            visitors,
        })
    }

    /// The waiting expeditions' swaps as starters, each working down its wants against the place's pops in their order, at the place's
    /// prices and spending no capacity (T30). What it gives leaves its cargo and what it receives is what it brings home.
    fn visitor_pass(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        exchange: &Exchange<'_>,
        second: bool,
    ) -> Result<(), DataError> {
        let pops = self.book.pops;
        for visitor in 0..self.visitors.len() {
            let row = pops + visitor;
            for (turn, get_good) in self.fuel_want_order(rules).into_iter().enumerate() {
                self.book.fuel_round = if turn < self.order.len() { 1 } else { 2 };
                if self.book.position(row, get_good).want == 0 {
                    continue;
                }
                for partner in 0..pops {
                    if self.parts.total(&self.book, partner, get_good) == 0 {
                        continue;
                    }
                    for &give_good in &self.order.clone() {
                        if self.book.position(row, get_good).want == 0 {
                            break;
                        }
                        if give_good == get_good
                            || self.book.position(partner, give_good).want == 0
                            || self.book.position(row, give_good).spare == 0
                            || (second
                                && !self.shares.scarce[give_good]
                                && !self.shares.scarce[get_good])
                        {
                            continue;
                        }
                        for source in 0..=place.buildings.len() {
                            self.visit_pair(
                                rules,
                                place,
                                exchange,
                                &VisitPair {
                                    visitor,
                                    resident: partner,
                                    resident_source: source,
                                    visitor_gets: get_good,
                                    visitor_gives: give_good,
                                },
                                true,
                            )?;
                        }
                    }
                }
            }
        }
        self.book.fuel_round = 0;
        Ok(())
    }

    /// A pop's turn with the waiting expeditions as its partners, after its turn with the pops: the starter works down its want
    /// `get_good` against each visitor's spare cargo (r5 3.7 lets any pop start a swap), spending no capacity on either side (T30).
    fn resident_turn_with_visitors(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        exchange: &Exchange<'_>,
        starter: usize,
        get_good: usize,
        second: bool,
    ) -> Result<(), DataError> {
        let pops = self.book.pops;
        for visitor in 0..self.visitors.len() {
            let row = pops + visitor;
            if self.book.position(row, get_good).spare == 0 {
                continue;
            }
            for &give_good in &self.order.clone() {
                if self.book.position(starter, get_good).want == 0 {
                    return Ok(());
                }
                if give_good == get_good
                    || self.book.position(row, give_good).want == 0
                    || self.parts.total(&self.book, starter, give_good) == 0
                    || (second && !self.shares.scarce[give_good] && !self.shares.scarce[get_good])
                {
                    continue;
                }
                for source in 0..=place.buildings.len() {
                    self.visit_pair(
                        rules,
                        place,
                        exchange,
                        &VisitPair {
                            visitor,
                            resident: starter,
                            resident_source: source,
                            visitor_gets: give_good,
                            visitor_gives: get_good,
                        },
                        false,
                    )?;
                }
            }
        }
        Ok(())
    }

    /// One swap, if any is allowed, between a waiting expedition and a pop: the largest receipt for the starter that passes every test
    /// at once (r5 3.7), where the visitor's receipt must also assign on every leg home for the very amount (not for a larger one).
    #[expect(
        clippy::too_many_lines,
        reason = "Sizing, the room retry, both receipts and every ledger of the day are one step and are kept together."
    )]
    fn visit_pair(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        exchange: &Exchange<'_>,
        pair: &VisitPair,
        visitor_starts: bool,
    ) -> Result<bool, DataError> {
        let VisitPair {
            visitor,
            resident,
            resident_source,
            visitor_gets,
            visitor_gives,
        } = *pair;
        let row = self.book.pops + visitor;
        // What the visitor still wants is read afresh at each source: an earlier source may have filled it.
        let want = self.book.position(row, visitor_gets).want;
        let get_spare = self
            .parts
            .source(&self.book, resident_source, resident, visitor_gets);
        let give_spare = self.book.position(row, visitor_gives).spare;
        // An animal sold from a herd is paid for into the herd's building, not the pop's store (CK-430).
        let (give_live, get_live) = (self.book.live[visitor_gives], self.book.live[visitor_gets]);
        let to_building =
            (get_live && !give_live && resident_source > 0).then(|| resident_source - 1);
        let resident_room =
            exchange.funded_room(place, &self.book, resident, visitor_gives, to_building)?;
        let resident_most = self
            .book
            .position(resident, visitor_gives)
            .want
            .min(give_spare)
            .min(self.shares.limit(resident, visitor_gives, true))
            .min(resident_room);
        let mut visitor_most = want
            .min(get_spare)
            .min(self.shares.limit(row, visitor_gets, false))
            .min(self.visitors[visitor].room(rules, visitor_gets, want));
        let (price_gets, price_gives) = (
            u128::from(place.prices_milli[visitor_gets]),
            u128::from(place.prices_milli[visitor_gives]),
        );
        let (volume_gets, volume_gives) = (
            u128::from(rules.goods[visitor_gets].volume_ml),
            u128::from(rules.goods[visitor_gives].volume_ml),
        );
        let (give, get) = loop {
            let sized = if visitor_starts {
                size_pair(
                    Prices {
                        give_price: price_gives,
                        get_price: price_gets,
                        give_volume: volume_gives,
                        get_volume: volume_gets,
                    },
                    visitor_most,
                    resident_most,
                    u128::MAX,
                    rules.swap_loss_limit_pm,
                )?
            } else {
                size_pair(
                    Prices {
                        give_price: price_gets,
                        get_price: price_gives,
                        give_volume: volume_gets,
                        get_volume: volume_gives,
                    },
                    resident_most,
                    visitor_most,
                    u128::MAX,
                    rules.swap_loss_limit_pm,
                )?
                .map(|(resident_gives, resident_gets)| (resident_gets, resident_gives))
            };
            let Some((give, get)) = sized else {
                return Ok(false);
            };
            // A smaller pair that barter pricing chose may not assign where a larger one does: the amount itself is tested.
            if self.visitors[visitor].fits(rules, visitor_gets, u128::from(get)) {
                break (give, get);
            }
            if get <= 1 {
                return Ok(false);
            }
            visitor_most = self.visitors[visitor].room(rules, visitor_gets, u128::from(get) - 1);
            if visitor_most == 0 {
                return Ok(false);
            }
        };
        let route = exchange.funded_route(
            place,
            &self.book,
            resident,
            visitor_gives,
            u128::from(give),
            to_building,
        )?;
        Exchange::ensure_route(route.as_ref(), give)?;
        let received_fleece =
            exchange.pay_source(place, resident_source, resident, visitor_gets, get)?;
        let offered_fleece = if exchange.live(visitor_gives).is_some() {
            let visit = &mut self.visitors[visitor];
            let name = &rules.goods[visitor_gives].id;
            let total = visit.cargo_fleece.get(name).copied().unwrap_or(0);
            let carried = crate::herd::fleece_share(total, visit.cargo[visitor_gives], give)?;
            visit.cargo_fleece.insert(name.clone(), total - carried);
            carried
        } else {
            0
        };
        let delivered = exchange.receive_funded(
            place,
            &mut self.book,
            &mut self.herds,
            resident,
            visitor_gives,
            give,
            offered_fleece,
            to_building,
            route,
        )?;
        let visit = &mut self.visitors[visitor];
        visit.cargo[visitor_gives] -= give;
        visit.received[visitor_gets] += get;
        if received_fleece > 0 {
            let total = visit
                .received_fleece
                .entry(rules.goods[visitor_gets].id.clone())
                .or_default();
            *total = total
                .checked_add(received_fleece)
                .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
        }
        self.book
            .settle_side(row, visitor_gives, give, true, visitor_gets, get, false);
        self.book.settle_side(
            resident,
            visitor_gets,
            get,
            resident_source == 0,
            visitor_gives,
            give,
            to_building.is_some(),
        );
        self.book.deliver(resident, visitor_gives, delivered);
        if rules.goods[visitor_gives].category_supplied("fuel", 1) > 0
            || rules.goods[visitor_gets].category_supplied("fuel", 1) > 0
            || rules.goods[visitor_gives].clothing_person_days > 0
            || rules.goods[visitor_gets].clothing_person_days > 0
        {
            self.book
                .refresh_fuel(rules, place, resident, exchange.estate_locks)?;
        }
        if resident_source > 0 {
            self.parts.spare[resident_source - 1][resident][visitor_gets] -= u128::from(get);
        }
        self.shares.receive(resident, visitor_gives, give, true);
        self.shares.receive(row, visitor_gets, get, false);
        Ok(true)
    }

    /// Free cargo follows unbudgeted need and does not spend purchase orders.
    fn give_unsold(
        &mut self,
        exchange: &Exchange<'_>,
        place: &mut PlaceState,
        good: usize,
        mut left: u64,
        mut fleece: u64,
    ) -> Result<(u64, u64), DataError> {
        let mut takers: Vec<(u128, usize)> = (0..self.book.pops)
            .filter_map(|pop| {
                let want = self.book.raw_position(pop, good).want;
                (want > 0).then_some((want, pop))
            })
            .collect();
        takers.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (want, pop) in takers {
            let room = exchange.room(place, pop, good)?;
            let give = u128::from(left).min(want).min(room);
            if give == 0 {
                continue;
            }
            let give = u64::try_from(give).unwrap_or(0);
            let carried = if exchange.live(good).is_some() {
                crate::herd::fleece_share(fleece, left, give)?
            } else {
                0
            };
            exchange.receive(place, &mut self.herds, pop, good, give, carried, None)?;
            fleece -= carried;
            left -= give;
        }
        Ok((left, fleece))
    }

    /// After the exchange each visitor loads for home and turns back, in the same noon step (r5 3.6): what it traded for is already
    /// aboard; then its unsold cargo as far as it fits, the goods worth most for their bulk first; what does not fit is given for
    /// nothing to the pops there that want it and have room, the neediest first, and thrown away only when nobody does (T38).
    fn finish(mut self, rules: &Rules, place: &mut PlaceState) -> Result<Vec<Visit>, DataError> {
        let locks = self.estate_locks.clone();
        let exchange = Exchange {
            estate_locks: Some(&locks),
            rules,
            house: place
                .buildings
                .iter()
                .position(|b| b.storehouse_accounts.is_some()),
        };
        let goods = rules.goods.len();
        for visitor in 0..self.visitors.len() {
            let mut loaded = self.visitors[visitor].received.clone();
            let mut worth: Vec<usize> = (0..goods)
                .filter(|good| self.visitors[visitor].cargo[*good] > 0)
                .collect();
            worth.sort_by(|a, b| {
                let bulk = |good: usize| u128::from(rules.goods[good].volume_ml.max(1));
                (u128::from(place.prices_milli[*b]) * bulk(*a))
                    .cmp(&(u128::from(place.prices_milli[*a]) * bulk(*b)))
                    .then(a.cmp(b))
            });
            for good in worth {
                let have = u128::from(self.visitors[visitor].cargo[good]);
                let expedition = &self.visitors[visitor].expedition;
                let bound = capacity_bound(rules, &self.visitors[visitor].expedition, good);
                let low = max_fitting(have.min(bound), &|units| {
                    let mut trial = loaded.clone();
                    let Some(total) = u64::try_from(units)
                        .ok()
                        .and_then(|units| trial[good].checked_add(units))
                    else {
                        return false;
                    };
                    trial[good] = total;
                    expedition.assigns_home(rules, &trial)
                });
                let take = u64::try_from(low).unwrap_or(0);
                if exchange.live(good).is_some() {
                    let visit = &mut self.visitors[visitor];
                    let name = &rules.goods[good].id;
                    let total = visit.cargo_fleece.get(name).copied().unwrap_or(0);
                    let carried = crate::herd::fleece_share(total, visit.cargo[good], take)?;
                    visit.cargo_fleece.insert(name.clone(), total - carried);
                    let received = visit.received_fleece.entry(name.clone()).or_default();
                    *received = received
                        .checked_add(carried)
                        .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                }
                loaded[good] += take;
                self.visitors[visitor].cargo[good] -= take;
            }
            for good in 0..goods {
                let mut left = self.visitors[visitor].cargo[good];
                if left == 0 {
                    continue;
                }
                let fleece = self.visitors[visitor]
                    .cargo_fleece
                    .remove(&rules.goods[good].id)
                    .unwrap_or(0);
                (left, _) = self.give_unsold(&exchange, place, good, left, fleece)?;
                if left > 0 {
                    place.counters.current.losses = place
                        .counters
                        .current
                        .losses
                        .checked_add(left)
                        .ok_or_else(|| {
                            missing_data(
                                "counters.losses".to_owned(),
                                "place loss counter overflow",
                            )
                        })?;
                    crate::add_counter_units(
                        &mut place.counters.current.lost,
                        goods,
                        good,
                        left,
                        "counters.lost",
                    )?;
                }
                self.visitors[visitor].cargo[good] = 0;
            }
            let visit = &mut self.visitors[visitor];
            visit.expedition.cargo = loaded;
            visit.expedition.fleece = std::mem::take(&mut visit.received_fleece);
            visit.expedition.traded = true;
            visit.expedition.start_back(rules)?;
        }
        Ok(self.visitors)
    }

    fn local_pass(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        second: bool,
    ) -> Result<(), DataError> {
        let locks = self.estate_locks.clone();
        let exchange = Exchange {
            estate_locks: Some(&locks),
            rules,
            house: place
                .buildings
                .iter()
                .position(|b| b.storehouse_accounts.is_some()),
        };
        // The expeditions waiting here start their swaps first, in the order they arrived (r5 3.7).
        self.visitor_pass(rules, place, &exchange, second)?;
        for starter in 0..self.capacity.len() {
            if !self.owns[starter] {
                continue;
            }
            let mut left = self.capacity[starter];
            for (turn_index, get_good) in self.fuel_want_order(rules).into_iter().enumerate() {
                self.book.fuel_round = if turn_index < self.order.len() { 1 } else { 2 };
                if self.book.hungry[starter] && rules.goods[get_good].kcal == 0 {
                    continue;
                }
                // For each want the starter tries the other pops in the place's order while it has capacity, then the waiting
                // expeditions in the order they arrived, which spend none on either side (T30).
                if left > 0 {
                    let mut turn = Turn {
                        exchange: &exchange,
                        order: &self.order,
                        starter,
                        get_good,
                    };
                    turn.work(
                        place,
                        &mut self.book,
                        &mut self.parts,
                        &mut self.shares,
                        &mut self.herds,
                        &mut left,
                        second,
                    )?;
                }
                if !self.visitors.is_empty() {
                    self.resident_turn_with_visitors(
                        rules, place, &exchange, starter, get_good, second,
                    )?;
                }
            }
            self.capacity[starter] = left;
        }
        self.book.fuel_round = 0;
        Ok(())
    }
}

/// Takes the goods that trips already under way are to take from a place out of what it could offer, on a copy (r5 3.5 item 9: a
/// forecast moves no goods and reserves none in the game, so this is only for the copy a look works on). Only the goods the place's
/// owners and pops would offer today go: a building's share of its stock that it sells, then each pop's spare above its own target,
/// never what they keep. A storehouse's goods leave its accounts as well as its physical stock, so the copy still passes the market's
/// accounting; the pop's own store goes before its account.
#[cfg(test)]
pub(crate) fn take_spoken(
    rules: &Rules,
    place: &mut PlaceState,
    spoken: &[u64],
) -> Result<(), DataError> {
    let opening = place.prices_milli.clone();
    let sells = building_market_sells(rules, place, &opening)?;
    let book = Book::new_with(rules, place, &opening, &[])?;
    let live = live_species(rules);
    for (good, units) in spoken.iter().enumerate().take(rules.goods.len()) {
        let mut left = *units;
        if let Some(species) = live[good] {
            // A live animal is offered from a herd above its standard level and from the animals given-up jobs hold (CK-430, 11b.1), never
            // from a stock: the herd and the jobs' animals fall by what is spoken for, within what is on offer.
            for (index, building) in place.buildings.iter_mut().enumerate() {
                let offer = u64::try_from(sells[index][good]).unwrap_or(u64::MAX);
                let Some(herd) = building.herds.get_mut(species) else {
                    continue;
                };
                let taken = left.min(offer).min(*herd);
                if let Some(total) = building
                    .recipe_state
                    .fleece
                    .get_mut(&rules.herd_species[species].animal)
                {
                    *total -= crate::herd::fleece_share(*total, *herd, taken)?;
                }
                *herd -= taken;
                left -= taken;
            }
            for job in place
                .trade
                .jobs
                .iter_mut()
                .filter(|job| job.given_up.is_some())
            {
                let taken = left.min(job.animals[species]);
                if let Some(total) = job.fleece.get_mut(&rules.herd_species[species].animal) {
                    *total -= crate::herd::fleece_share(*total, job.animals[species], taken)?;
                }
                job.animals[species] -= taken;
                left -= taken;
            }
            continue;
        }
        for (index, building) in place.buildings.iter_mut().enumerate() {
            if left == 0 {
                break;
            }
            let offer = u64::try_from(sells[index][good]).unwrap_or(u64::MAX);
            let held = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[good], |accounts| accounts.communal[good]);
            let taken = left.min(offer).min(held).min(building.stock[good]);
            building.stock[good] -= taken;
            if let Some(accounts) = &mut building.storehouse_accounts {
                accounts.communal[good] -= taken;
            }
            left -= taken;
        }
        for pop in 0..place.pops.len() {
            if left == 0 {
                break;
            }
            let spare = u64::try_from(book.position(pop, good).spare).unwrap_or(u64::MAX);
            let owed = left.min(spare);
            left -= owed - take_from_pop(place, pop, good, owed);
        }
    }
    Ok(())
}

/// Takes up to `units` of a good out of a pop's holding on a copy: its own store first, then its account in a storehouse (whose physical
/// stock falls with it, so the accounts still balance). Returns how many it could not take.
#[cfg(test)]
fn take_from_pop(place: &mut PlaceState, pop: usize, good: usize, units: u64) -> u64 {
    let own = units.min(place.pops[pop].stock[good]);
    place.pops[pop].stock[good] -= own;
    let mut owed = units - own;
    for building in &mut place.buildings {
        if owed == 0 {
            break;
        }
        if let Some(accounts) = &mut building.storehouse_accounts {
            let taken = owed.min(accounts.pops[pop][good]).min(building.stock[good]);
            accounts.pops[pop][good] -= taken;
            building.stock[good] -= taken;
            owed -= taken;
        }
    }
    owed
}

/// Stages the departure of an expedition of the pop `pop` on a copy of its home: what the job gathers from the pop (its cargo and its
/// supplies, as far as it holds them) has left its holding, as it has by the time the expedition stands at the destination, so the visit
/// counts it once, aboard, and not also at home (T45).
///
/// # Errors
/// A holding that cannot be read.
#[cfg(test)]
pub(crate) fn stage_departure(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    cargo: &[u64],
    supplies: &[u64],
) -> Result<(), DataError> {
    for good in 0..rules.goods.len() {
        let wanted = cargo[good].saturating_add(supplies[good]);
        let held = u64::try_from(pop_market_holding(place, pop, good)?).unwrap_or(u64::MAX);
        take_from_pop(place, pop, good, wanted.min(held));
    }
    Ok(())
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

pub(crate) fn place_totals_with_locks(
    rules: &Rules,
    place: &PlaceState,
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(Vec<u128>, Vec<u128>), DataError> {
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place)
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?,
        )
    };
    let supply = view.as_ref().unwrap_or(place);
    let book = Book::new_with_views(
        rules,
        place,
        supply,
        &place.prices_milli,
        &[],
        taste,
        Some(locks),
    )?;
    let parts = BuildingParts::new_with(rules, supply, &place.prices_milli, 0)?;
    let goods = rules.goods.len();
    let (mut want, mut spare) = (vec![0_u128; goods], vec![0_u128; goods]);
    for pop in 0..place.pops.len() {
        for good in 0..goods {
            want[good] = want[good].saturating_add(book.position(pop, good).want);
            spare[good] = spare[good].saturating_add(parts.total(&book, pop, good));
        }
    }
    Ok((want, spare))
}

/// One pop's position for every good as the exchange counts it, without what its jobs lack (which is not a want of its own): what it
/// wants (a deficit against its target) and what it can offer (its spare and its shares of the buildings'), and whether it is hungry
/// (under 60 days of food, rule 18).
pub(crate) struct TraderView {
    /// The deficit against its target, by good.
    pub(crate) deficit: Vec<u128>,
    /// The target, by good.
    pub(crate) target: Vec<u128>,
    /// What it could offer, by good.
    pub(crate) spare: Vec<u128>,
    /// Whether it holds less than 60 days of food.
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
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place)
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?,
        )
    };
    let supply = view.as_ref().unwrap_or(place);
    let book = Book::new_with_views(
        rules,
        place,
        supply,
        &place.prices_milli,
        &[],
        taste,
        Some(locks),
    )?;
    let parts = BuildingParts::new_with(rules, supply, &place.prices_milli, 0)?;
    let goods = rules.goods.len();
    let (mut deficit, mut target, mut spare) = (
        vec![0_u128; goods],
        vec![0_u128; goods],
        vec![0_u128; goods],
    );
    let live = live_species(rules);
    let (_, job_animals) = trade::lacks(rules, place);
    for good in 0..goods {
        // The trader's own shortfall against its own target (r5 3.5 item 1), not what its market budget funds: the look plans from the raw
        // want, less the waiting jobs' lack (which stays the jobs' own want and never cancels the household's of the same good). A live
        // good's raw target also holds the jobs' lack of the animal (a waiting ox-cart's draught cattle: `Book::new_with` adds it so the
        // exchange can fund it), which is no deficit against the trader's own herd and no share of its target: both come from its own herd
        // position, and the exchange keeps the funded claim of the build.
        let waiting_draught = live[good].map_or(0, |species| u128::from(job_animals[pop][species]));
        let position = book.raw_position(pop, good);
        deficit[good] = position
            .want
            .saturating_sub(book.lack[pop][good])
            .saturating_sub(waiting_draught);
        target[good] = book.target[pop][good].saturating_sub(waiting_draught);
        spare[good] = parts.total(&book, pop, good);
    }
    Ok(TraderView {
        deficit,
        target,
        spare,
        hungry: book.hungry[pop],
    })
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

pub(crate) fn market_claims_of_others_with_locks(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Vec<u128>, DataError> {
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place)
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?,
        )
    };
    let supply = view.as_ref().unwrap_or(place);
    let book = Book::new_with_views(
        rules,
        place,
        supply,
        &place.prices_milli,
        &[],
        taste,
        Some(locks),
    )?;
    let goods = rules.goods.len();
    let mut claims = vec![0_u128; goods];
    for other in (0..place.pops.len()).filter(|other| *other != pop) {
        for (good, claim) in claims.iter_mut().enumerate() {
            *claim = claim.saturating_add(book.position(other, good).want);
        }
    }
    Ok(claims)
}

fn run_place_exchange_with_taste(
    rules: &Rules,
    place: &mut PlaceState,
    opening: &[u64],
    visitors: Vec<Visit>,
    taste: Option<&crate::TasteSnapshot<'_>>,
    locks: crate::contracts::PlaceEstateLocks,
) -> Result<Vec<Visit>, DataError> {
    if place.pops.len() < 2 && visitors.is_empty() {
        return Ok(visitors);
    }
    let mut day = PlaceDay::new_with_locks(rules, place, opening, visitors, taste, locks)?;
    day.local_pass(rules, place, false)?;
    day.shares.second_pass(&day.book, &day.parts)?;
    day.local_pass(rules, place, true)?;
    day.finish(rules, place)
}

/// A turn between two places uses the seller's price for each good and the starter's capacity.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A turn settles both places against their opening ledgers and shared allocations."
)]
fn neighbour_turn(
    rules: &Rules,
    starter_place: &mut PlaceState,
    partner_place: &mut PlaceState,
    starter_day: &mut PlaceDay,
    partner_day: &mut PlaceDay,
    shares: &mut NeighbourShares,
    starter_index: usize,
    partner_index: usize,
    second: bool,
) -> Result<(), DataError> {
    let starter_locks = starter_day.estate_locks.clone();
    let partner_locks = partner_day.estate_locks.clone();
    let se = Exchange {
        estate_locks: Some(&starter_locks),
        rules,
        house: starter_place
            .buildings
            .iter()
            .position(|b| b.storehouse_accounts.is_some()),
    };
    let pe = Exchange {
        estate_locks: Some(&partner_locks),
        rules,
        house: partner_place
            .buildings
            .iter()
            .position(|b| b.storehouse_accounts.is_some()),
    };
    for starter in 0..starter_place.pops.len() {
        for (turn_index, get_good) in starter_day.fuel_want_order(rules).into_iter().enumerate() {
            starter_day.book.fuel_round = if turn_index < starter_day.order.len() {
                1
            } else {
                2
            };
            partner_day.book.fuel_round = starter_day.book.fuel_round;
            if starter_day.book.hungry[starter] && rules.goods[get_good].kcal == 0 {
                continue;
            }
            for partner in 0..partner_place.pops.len() {
                for &give_good in &starter_day.order {
                    if starter_day.capacity[starter] == 0
                        || starter_day.book.position(starter, get_good).want == 0
                    {
                        break;
                    }
                    if give_good == get_good
                        || partner_day.book.position(partner, give_good).want == 0
                        || (second
                            && !shares.scarce[starter_index][give_good]
                            && !shares.scarce[partner_index][get_good])
                    {
                        continue;
                    }
                    for ss in 0..=starter_place.buildings.len() {
                        for ps in 0..=partner_place.buildings.len() {
                            let give_stock =
                                starter_day
                                    .parts
                                    .source(&starter_day.book, ss, starter, give_good);
                            let get_stock =
                                partner_day
                                    .parts
                                    .source(&partner_day.book, ps, partner, get_good);
                            let gb = (starter_day.book.live[give_good]
                                && !starter_day.book.live[get_good]
                                && ss > 0)
                                .then(|| ss - 1);
                            let pb = (partner_day.book.live[get_good]
                                && !partner_day.book.live[give_good]
                                && ps > 0)
                                .then(|| ps - 1);
                            let get_room = se.funded_room(
                                starter_place,
                                &starter_day.book,
                                starter,
                                get_good,
                                gb,
                            )?;
                            let give_room = pe.funded_room(
                                partner_place,
                                &partner_day.book,
                                partner,
                                give_good,
                                pb,
                            )?;
                            let get_limit = if shares.scarce[partner_index][get_good] {
                                shares.left[partner_index][starter_index][starter][get_good]
                            } else {
                                u128::MAX
                            };
                            let give_limit = if shares.scarce[starter_index][give_good] {
                                shares.left[starter_index][partner_index][partner][give_good]
                            } else {
                                u128::MAX
                            };
                            let prices = Prices {
                                give_price: u128::from(starter_place.prices_milli[give_good]),
                                get_price: u128::from(partner_place.prices_milli[get_good]),
                                give_volume: u128::from(rules.goods[give_good].volume_ml),
                                get_volume: u128::from(rules.goods[get_good].volume_ml),
                            };
                            let Some((give, get)) = size_pair(
                                prices,
                                starter_day
                                    .book
                                    .position(starter, get_good)
                                    .want
                                    .min(get_stock)
                                    .min(get_limit)
                                    .min(get_room),
                                partner_day
                                    .book
                                    .position(partner, give_good)
                                    .want
                                    .min(give_stock)
                                    .min(give_limit)
                                    .min(give_room),
                                starter_day.capacity[starter],
                                rules.swap_loss_limit_pm,
                            )?
                            else {
                                continue;
                            };
                            let starter_route = se.funded_route(
                                starter_place,
                                &starter_day.book,
                                starter,
                                get_good,
                                u128::from(get),
                                gb,
                            )?;
                            let partner_route = pe.funded_route(
                                partner_place,
                                &partner_day.book,
                                partner,
                                give_good,
                                u128::from(give),
                                pb,
                            )?;
                            Exchange::ensure_route(starter_route.as_ref(), get)?;
                            Exchange::ensure_route(partner_route.as_ref(), give)?;
                            let starter_fleece =
                                se.pay_source(starter_place, ss, starter, give_good, give)?;
                            let partner_fleece =
                                pe.pay_source(partner_place, ps, partner, get_good, get)?;
                            let starter_delivered = se.receive_funded(
                                starter_place,
                                &mut starter_day.book,
                                &mut starter_day.herds,
                                starter,
                                get_good,
                                get,
                                partner_fleece,
                                gb,
                                starter_route,
                            )?;
                            let partner_delivered = pe.receive_funded(
                                partner_place,
                                &mut partner_day.book,
                                &mut partner_day.herds,
                                partner,
                                give_good,
                                give,
                                starter_fleece,
                                pb,
                                partner_route,
                            )?;
                            starter_day.book.settle_side(
                                starter,
                                give_good,
                                give,
                                ss == 0,
                                get_good,
                                get,
                                gb.is_some(),
                            );
                            partner_day.book.settle_side(
                                partner,
                                get_good,
                                get,
                                ps == 0,
                                give_good,
                                give,
                                pb.is_some(),
                            );
                            starter_day
                                .book
                                .deliver(starter, get_good, starter_delivered);
                            partner_day
                                .book
                                .deliver(partner, give_good, partner_delivered);
                            if ss > 0 {
                                starter_day.parts.spare[ss - 1][starter][give_good] -=
                                    u128::from(give);
                            }
                            if ps > 0 {
                                partner_day.parts.spare[ps - 1][partner][get_good] -=
                                    u128::from(get);
                            }
                            if shares.scarce[starter_index][give_good] {
                                shares.left[starter_index][partner_index][partner][give_good] -=
                                    u128::from(give);
                            }
                            if shares.scarce[partner_index][get_good] {
                                shares.left[partner_index][starter_index][starter][get_good] -=
                                    u128::from(get);
                            }
                            starter_day.capacity[starter] -= u128::from(give) * prices.give_volume
                                + u128::from(get) * prices.get_volume;
                            if rules.goods[give_good].category_supplied("fuel", 1) > 0
                                || rules.goods[get_good].category_supplied("fuel", 1) > 0
                                || rules.goods[give_good].clothing_person_days > 0
                                || rules.goods[get_good].clothing_person_days > 0
                            {
                                starter_day.book.refresh_fuel(
                                    rules,
                                    starter_place,
                                    starter,
                                    Some(&starter_locks),
                                )?;
                                partner_day.book.refresh_fuel(
                                    rules,
                                    partner_place,
                                    partner,
                                    Some(&partner_locks),
                                )?;
                            }
                        }
                    }
                }
            }
        }
    }
    starter_day.book.fuel_round = 0;
    partner_day.book.fuel_round = 0;
    Ok(())
}

/// One starter's work on one want (rule 17): the other pops in the place's order, and with each the goods it wants that the starter
/// has to spare.
struct Turn<'a> {
    exchange: &'a Exchange<'a>,
    order: &'a [usize],
    starter: usize,
    get_good: usize,
}

impl Turn<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "One turn works the place, the day's book, parts, shares and herd wants with the starter's capacity."
    )]
    fn work(
        &mut self,
        place: &mut PlaceState,
        book: &mut Book,
        parts: &mut BuildingParts,
        shares: &mut Shares,
        herds: &mut HerdWants,
        capacity: &mut u128,
        second: bool,
    ) -> Result<(), DataError> {
        let rules = self.exchange.rules;
        for partner in 0..place.pops.len() {
            if partner == self.starter || parts.total(book, partner, self.get_good) == 0 {
                continue;
            }
            for &give_good in self.order {
                if *capacity == 0 || book.position(self.starter, self.get_good).want == 0 {
                    return Ok(());
                }
                if give_good == self.get_good
                    || book.position(partner, give_good).want == 0
                    || parts.total(book, self.starter, give_good) == 0
                    || (second && !shares.scarce[give_good] && !shares.scarce[self.get_good])
                {
                    continue;
                }
                for starter_source in 0..=place.buildings.len() {
                    for partner_source in 0..=place.buildings.len() {
                        let give_spare =
                            parts.source(book, starter_source, self.starter, give_good);
                        let get_spare = parts.source(book, partner_source, partner, self.get_good);
                        // An animal sold from a herd is paid for into the herd's building, not the pop's store (CK-430).
                        let (give_live, get_live) =
                            (book.live[give_good], book.live[self.get_good]);
                        let get_to_building = (give_live && !get_live && starter_source > 0)
                            .then(|| starter_source - 1);
                        let give_to_building = (get_live && !give_live && partner_source > 0)
                            .then(|| partner_source - 1);
                        let Some((give, get)) = best_pair_rooms(
                            self.exchange,
                            place,
                            book,
                            [self.starter, partner],
                            [give_good, self.get_good],
                            *capacity,
                            [
                                give_spare,
                                get_spare,
                                shares.limit(partner, give_good, false),
                                shares.limit(self.starter, self.get_good, false),
                            ],
                            [get_to_building, give_to_building],
                        )?
                        else {
                            continue;
                        };
                        let trade = Trade {
                            starter: self.starter,
                            partner,
                            give_good,
                            give_units: give,
                            get_good: self.get_good,
                            get_units: get,
                            starter_source,
                            partner_source,
                            get_to_building,
                            give_to_building,
                        };
                        let delivered = self.exchange.apply(place, book, herds, trade)?;
                        book.settle(trade);
                        book.deliver(self.starter, self.get_good, delivered[0]);
                        book.deliver(partner, give_good, delivered[1]);
                        if rules.goods[give_good].category_supplied("fuel", 1) > 0
                            || rules.goods[self.get_good].category_supplied("fuel", 1) > 0
                            || rules.goods[give_good].clothing_person_days > 0
                            || rules.goods[self.get_good].clothing_person_days > 0
                        {
                            book.refresh_fuel(
                                rules,
                                place,
                                self.starter,
                                self.exchange.estate_locks,
                            )?;
                            book.refresh_fuel(rules, place, partner, self.exchange.estate_locks)?;
                        }
                        if starter_source > 0 {
                            parts.spare[starter_source - 1][self.starter][give_good] -=
                                u128::from(give);
                        }
                        if partner_source > 0 {
                            parts.spare[partner_source - 1][partner][self.get_good] -=
                                u128::from(get);
                        }
                        shares.receive(partner, give_good, give, false);
                        shares.receive(self.starter, self.get_good, get, false);
                        *capacity -= u128::from(give)
                            * u128::from(rules.goods[give_good].volume_ml)
                            + u128::from(get) * u128::from(rules.goods[self.get_good].volume_ml);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod share_tests {
    use super::*;
    use crate::swap_tests;

    #[test]
    fn ck522_building_input_receipt_is_not_personal_spare() {
        let rules = swap_tests::rules();
        let honey = swap_tests::good(&rules, "honey");
        for household in [0_u64, 2] {
            let mut place = swap_tests::place(&rules, 1);
            place.pops[0].stock[honey] = 0;
            let building = swap_tests::add_building(&rules, &mut place, "farm", 1);
            place.buildings[building].method_levels[0] = 1;
            let width = rules.goods.len();
            let mut book = Book::from_parts(vec![vec![0; width]], vec![vec![0; width]]);
            book.fuel_data = vec![(0, 0); width];
            book.funded = Some(vec![vec![
                crate::budget::Want {
                    tier: 0,
                    units: 5,
                    value: 5,
                    funded: 5,
                    funded_value: 5,
                    destination: crate::budget::Destination::BuildingInput {
                        building,
                        good: honey,
                    },
                },
                crate::budget::Want {
                    tier: 1,
                    units: u128::from(household),
                    value: u128::from(household),
                    funded: u128::from(household),
                    funded_value: u128::from(household),
                    destination: crate::budget::Destination::Household(honey),
                },
            ]]);
            let exchange = Exchange {
                estate_locks: None,
                rules: &rules,
                house: None,
            };
            let total = 5 + household;
            let route = exchange
                .funded_route(&place, &book, 0, honey, u128::from(total), None)
                .unwrap();
            let mut herds = herd_wants(&rules, &place).unwrap();
            let delivered = exchange
                .receive_funded(
                    &mut place, &mut book, &mut herds, 0, honey, total, 0, None, route,
                )
                .unwrap();
            book.settle_side(0, honey, 0, false, honey, total, false);
            book.deliver(0, honey, delivered);
            assert_eq!(place.buildings[building].stock[honey], 5);
            assert_eq!(place.pops[0].stock[honey], household);
            // A later turn in this same book may offer only the household part.
            assert_eq!(book.position(0, honey).spare, u128::from(household));
            if household > 0 {
                exchange.pay(&mut place, 0, honey, household).unwrap();
            }
            assert!(exchange.pay(&mut place, 0, honey, 1).is_err());
            assert_eq!(place.buildings[building].stock[honey], 5);
        }
    }

    #[test]
    fn partial_resale_takes_the_held_animals_proportional_fleece() {
        let rules = swap_tests::herd_rules();
        let mut place = swap_tests::place(&rules, 1);
        let mut animals = vec![0; rules.herd_species.len()];
        animals[0] = 10;
        place.trade.jobs.push(crate::Job {
            number: 1,
            pop: 0,
            kind: crate::JobKind::Held {
                origin: animals.clone(),
            },
            made: 0,
            need_goods: vec![0; rules.goods.len()],
            need_animals: vec![0; rules.herd_species.len()],
            stock: vec![0; rules.goods.len()],
            animals,
            fleece: BTreeMap::from([("cattle".into(), 60_000)]),
            hands: None,
            given_up: Some(0),
        });
        let exchange = Exchange {
            estate_locks: None,
            rules: &rules,
            house: None,
        };
        let cattle = swap_tests::good(&rules, "cattle");
        assert_eq!(
            exchange.pay_source(&mut place, 0, 0, cattle, 5).unwrap(),
            30_000
        );
        assert_eq!(place.trade.jobs[0].animals[0], 5);
        assert_eq!(place.trade.jobs[0].fleece["cattle"], 30_000);
    }

    #[test]
    fn comfort_fuel_paid_into_building_only_enters_set_aside_when_drawn() {
        let rules = swap_tests::rules();
        let mut place = swap_tests::place(&rules, 1);
        swap_tests::small(&mut place, 1);
        let building = swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[building].method_levels[0] = 1;
        place.buildings[building].employment[0].workers = 1;
        place.pops[0].employment[building].workers = 1;
        place.dh_months = vec![10_000; 12];
        let peat = swap_tests::good(&rules, "peat");
        let wood = swap_tests::good(&rules, "hardwood");
        let target = fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap();
        place.pops[0].stock[wood] = u64::try_from(target / 1000).unwrap();
        place.pops[0].consumption.hearth_milli = u64::try_from(target % 1000).unwrap();
        let width = rules.goods.len();
        let mut book = Book::from_parts(vec![vec![0; width]], vec![vec![0; width]]);
        book.funded = Some(vec![vec![crate::budget::Want {
            tier: 5,
            units: 700,
            value: 6000,
            funded: 700,
            funded_value: 6000,
            destination: crate::budget::Destination::ComfortFuel,
        }]]);
        let exchange = Exchange {
            estate_locks: None,
            rules: &rules,
            house: None,
        };
        let route = exchange
            .funded_route(&place, &book, 0, peat, 1, Some(building))
            .unwrap();
        let mut herds = herd_wants(&rules, &place).unwrap();
        exchange
            .receive_funded(
                &mut place,
                &mut book,
                &mut herds,
                0,
                peat,
                1,
                0,
                Some(building),
                route,
            )
            .unwrap();
        assert_eq!(place.buildings[building].stock[peat], 1);
        assert_eq!(place.pops[0].consumption.comfort_milli, 0);
        assert_eq!(
            fuel::fuel_holding(
                &rules,
                &place.pops[0].stock,
                place.pops[0].consumption.hearth_milli
            )
            .unwrap(),
            target
        );
        let row = &book.funded.as_ref().unwrap()[0][0];
        assert_eq!((row.funded, row.funded_value), (0, 0));
        let prices = place.prices_milli.clone();
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; width],
            ..Default::default()
        };
        fuel::draw_and_burn_with_owners(
            &rules,
            &mut place,
            0,
            &prices,
            &mut ledger,
            &[vec![1]],
            &mut [vec![0; width]],
            0,
        )
        .unwrap();
        assert_eq!(place.buildings[building].stock[peat], 0);
        assert_eq!(place.pops[0].consumption.comfort_milli, 700);
    }

    #[test]
    fn a_residents_received_head_does_not_become_an_offer() {
        let mut book = Book::from_parts(vec![vec![0, 0]], vec![vec![0, 1]]);
        book.live[0] = true;
        book.funded = Some(vec![vec![]]);
        book.fuel_data = vec![(0, 1), (0, 1)];
        book.settle_side(0, 1, 1, true, 0, 1, false);
        assert_eq!(book.holding[0][0], 0);
        assert_eq!(book.position(0, 0).spare, 0);
    }

    #[test]
    fn exchange_fuel_wants_use_the_same_funded_heat_and_value_as_price_orders() {
        let rules = swap_tests::rules();
        let wood = swap_tests::good(&rules, "hardwood");
        let peat = swap_tests::good(&rules, "peat");
        let width = rules.goods.len();
        let mut book = Book::from_parts(vec![vec![0; width]], vec![vec![0; width]]);
        book.fuel_data = rules
            .goods
            .iter()
            .map(|g| (g.category_supplied("fuel", 1), g.base_price))
            .collect();
        book.funded = Some(vec![vec![crate::budget::Want {
            tier: 0,
            units: 1050,
            value: 9000,
            funded: 1050,
            funded_value: 9000,
            destination: crate::budget::Destination::Fuel,
        }]]);
        assert_eq!(book.position(0, wood).want, 0);
        assert_eq!(book.position(0, peat).want, 1);
        book.funded.as_mut().unwrap()[0][0].funded_value = 10_000;
        assert_eq!(book.position(0, wood).want, 1);
    }

    #[test]
    fn food_then_opening_price_fuel_then_comfort() {
        let rules = swap_tests::rules();
        let oats = swap_tests::good(&rules, "oats");
        let wood = swap_tests::good(&rules, "hardwood");
        let peat = swap_tests::good(&rules, "peat");
        let herbs = swap_tests::good(&rules, "herbs");
        let mut opening = vec![100; rules.goods.len()];
        opening[peat] = 60;
        let mut moved = opening.clone();
        moved[peat] = 90;
        let order = want_order_at_prices(&rules, &moved, &opening);
        let rank = |good| order.iter().position(|&g| g == good).unwrap();
        assert!(rank(oats) < rank(peat));
        assert!(rank(peat) < rank(wood));
        assert!(rank(wood) < rank(herbs));
    }

    #[test]
    fn outside_room_uses_the_goods_cap_even_when_the_store_is_full() {
        let rules = swap_tests::rules();
        let mut place = swap_tests::place(&rules, 1);
        let wood = swap_tests::good(&rules, "hardwood");
        let oats = swap_tests::good(&rules, "oats");
        place.pops[0].stock[oats] = u64::MAX / 100_000;
        let exchange = Exchange {
            estate_locks: None,
            rules: &rules,
            house: None,
        };
        let people = Exchange::people(&place, 0).unwrap();
        let (cap, capacity) = pop_store_limits(&rules, people, wood).unwrap();
        let ordinary = room_by_cap_and_volume(
            &rules,
            &place.pops[0].stock,
            wood,
            cap,
            capacity,
            None,
            u64::MAX,
        )
        .unwrap();
        assert_eq!(
            exchange.room(&place, 0, wood).unwrap(),
            u128::from(ordinary)
        );
        assert_eq!(exchange.room(&place, 0, oats).unwrap(), 0);
    }

    #[test]
    fn room_grid_keeps_ordinary_full_store_rule_and_outside_receipt_parity() {
        let mut rules = swap_tests::rules();
        let wood = swap_tests::good(&rules, "hardwood");
        let oats = swap_tests::good(&rules, "oats");
        let fish = swap_tests::good(&rules, "white_fish");
        rules.goods[fish].volume_ml = 0;
        let mut place = swap_tests::place(&rules, 1);
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        rules.goods[wood].pop_limit_milli = 5_000;
        for (stock_oats, held_wood) in [(0, 0), (20, 2), (21, 5), (22, 6)] {
            place.pops[0].stock[oats] = stock_oats;
            place.pops[0].stock[wood] = held_wood;
            let exchange = Exchange {
                estate_locks: None,
                rules: &rules,
                house: None,
            };
            let (cap, capacity) = pop_store_limits(&rules, 1, wood).unwrap();
            let stock = &place.pops[0].stock;
            let ordinary =
                room_by_cap_and_volume(&rules, stock, wood, cap, capacity, None, u64::MAX).unwrap();
            assert_eq!(
                exchange.room(&place, 0, wood).unwrap(),
                u128::from(ordinary)
            );
            let free = capacity.saturating_sub(volume_used(&rules, stock, None).unwrap());
            for good in [oats, fish] {
                let (cap, _) = pop_store_limits(&rules, 1, good).unwrap();
                let by_cap = u128::from(cap.saturating_sub(stock[good]));
                let volume = u128::from(rules.goods[good].volume_ml);
                let expected = if free == 0 {
                    0
                } else if volume == 0 {
                    by_cap
                } else {
                    by_cap.min(free / volume)
                };
                assert_eq!(exchange.room(&place, 0, good).unwrap(), expected);
            }
        }
    }

    #[test]
    fn fuel_wants_use_one_fixed_funded_deficit() {
        let rules = swap_tests::rules();
        let mut place = swap_tests::place(&rules, 1);
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        swap_tests::settle_the_rest(&rules, &mut place, &[]);
        swap_tests::spare(&rules, &mut place, 0, "wool", 1000);
        let wood = swap_tests::good(&rules, "hardwood");
        let peat = swap_tests::good(&rules, "peat");
        let target = fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap();
        let supply = rules.goods[wood].category_supplied("fuel", 1);
        for (deficit, w, p) in [
            (1, 0, 0),
            (700, 0, 1),
            (701, 0, 1),
            (1000, 0, 1),
            (1400, 1, 2),
        ] {
            let held = target - deficit;
            place.pops[0].stock[wood] = u64::try_from(held / supply).unwrap();
            place.pops[0].stock[peat] = 0;
            place.pops[0].consumption.hearth_milli = u64::try_from(held % supply).unwrap();
            let mut book = Book::new(&rules, &place, &place.prices_milli).unwrap();
            assert_eq!(
                (book.position(0, wood).want, book.position(0, peat).want),
                (w, p)
            );
            if deficit == 1000 {
                place.pops[0].stock[peat] = 1;
                book.refresh_fuel(&rules, &place, 0, None).unwrap();
                assert_eq!(
                    (book.position(0, wood).want, book.position(0, peat).want),
                    (0, 1),
                    "refresh never refills or spends fixed orders"
                );
                let next = Book::new(&rules, &place, &place.prices_milli).unwrap();
                assert_eq!(
                    (next.position(0, wood).want, next.position(0, peat).want),
                    (0, 0)
                );
            }
        }
    }

    #[test]
    fn fuel_spare_is_recounted_after_a_load_leaves() {
        let rules = swap_tests::rules();
        let mut place = swap_tests::place(&rules, 1);
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        let wood = swap_tests::good(&rules, "hardwood");
        let peat = swap_tests::good(&rules, "peat");
        place.prices_milli[wood] = 100;
        place.prices_milli[peat] = 60;
        place.pops[0].stock[wood] = 7;
        place.pops[0].consumption.hearth_milli = 300;
        place.pops[0].stock[peat] = 1;
        let mut book = Book::new(&rules, &place, &place.prices_milli).unwrap();
        assert_eq!(
            (book.position(0, wood).spare, book.position(0, peat).spare),
            (0, 1)
        );
        place.pops[0].stock[peat] = 0;
        book.refresh_fuel(&rules, &place, 0, None).unwrap();
        assert_eq!(
            (book.position(0, wood).spare, book.position(0, peat).spare),
            (0, 0)
        );
        assert_eq!(place.pops[0].consumption.hearth_milli, 300);
    }

    #[test]
    fn wealth_counts_personal_accounts_and_whole_building_holdings_once() {
        let rules = swap_tests::rules();
        let mut place = swap_tests::place(&rules, 2);
        for pop in &mut place.pops {
            pop.stock.fill(0);
            pop.dependents = 0;
        }
        place.pops[0].workers = 2;
        place.pops[1].workers = 3;
        let fish = swap_tests::good(&rules, "white_fish");
        let wood = swap_tests::good(&rules, "hardwood");
        place.prices_milli.fill(1);
        place.pops[0].stock[fish] = 10;
        place.pops[0].stock[wood] = 7;
        place.pops[1].stock[fish] = 20;
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        swap_tests::own(&mut place, farm, 0, 1);
        swap_tests::own(&mut place, farm, 1, 1);
        let house = swap_tests::storehouse(&rules, &mut place);
        let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
        accounts.pops[0][fish] = 5;
        accounts.communal[fish] = 30;
        accounts.communal[wood] = 9_000;
        place.buildings[house].stock[fish] = 35;
        place.buildings[house].stock[wood] = 9_000;
        let book = Book::new(&rules, &place, &place.prices_milli).unwrap();
        let parts = BuildingParts::new(&rules, &place, &place.prices_milli).unwrap();
        let shares = Shares::new(&book, &parts, &place).unwrap();
        assert!(
            building_market_sells(&rules, &place, &place.prices_milli).unwrap()[house][wood] > 0
        );
        assert_eq!(parts.total(&book, 0, wood), 3_600);
        assert_eq!(parts.total(&book, 1, wood), 5_400);
        assert_eq!(shares.wealth, [(3_634, 2), (5_438, 3)]);
    }
}

#[cfg(test)]
mod visit_tests {
    use ck_sim::Canonical;
    use std::collections::BTreeMap;

    use super::*;
    use crate::expedition_tests::{at, hours, the_plan, tick, two_places};
    use crate::swap_tests::{PEASANT, THIRD, good, herd_rules, set_price, spare, target, want};

    #[test]
    fn ck454_price_and_exchange_books_share_partly_funded_building_salt() {
        use crate::swap_tests::{add_building, own};
        let mut rules = herd_rules();
        let farm = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .unwrap();
        let method = farm
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        farm.methods[method].recipes[0].work_milli = 366_000;
        farm.methods[method].recipes[0].extra_inputs[0]
            .quantity
            .numerator = 2000;
        farm.methods[method].recipes[0].extra_inputs[0]
            .quantity
            .denominator = 1;
        let salt = good(&rules, "sea_salt");
        let hardwood = good(&rules, "hardwood");
        rules.goods[hardwood].base_price = 15;
        let mut place = crate::swap_tests::place(&rules, 1);
        let building = add_building(&rules, &mut place, "farm", 1);
        own(&mut place, building, 0, 1);
        place.pops[0].stock.fill(0);
        place.pops[0].consumption.hearth_milli = 7300;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].cells = crate::population::Population::default();
        place.buildings[building].units = 100;
        place.buildings[building].method_levels[method] = 1;
        place.buildings[building]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        place.buildings[building]
            .recipe_state
            .pantry_milli
            .insert("cow_milk".into(), 2500);
        place.buildings[building]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1000);
        // One load is assigned to tools; the other funds one salt unit.
        place.buildings[building].stock[hardwood] = 2;
        let orders = crate::daily_market_orders(&rules, &place).unwrap();
        let book = Book::new(&rules, &place, &place.prices_milli).unwrap();
        let row = book.funded.as_ref().unwrap()[0]
            .iter()
            .find(|row| {
                row.destination
                    == crate::budget::Destination::BuildingInput {
                        building,
                        good: salt,
                    }
            })
            .unwrap();
        assert_eq!(
            (row.units, row.funded, row.funded_value),
            (2, 1, 15_000),
            "rows: {:?}",
            book.funded
        );
        assert_eq!(orders.buy_units[salt], 1);
    }

    #[test]
    fn ck454_building_input_snapshots_do_not_pool_two_owners_budgets() {
        use crate::swap_tests::{add_building, own};
        let mut rules = herd_rules();
        let farm = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .unwrap();
        let method = farm
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        farm.methods[method].recipes[0].work_milli = 366_000;
        farm.methods[method].recipes[0].extra_inputs.clear();
        let feathers = good(&rules, "feathers");
        let hardwood = good(&rules, "hardwood");
        rules.goods[feathers].base_price = 1;
        let mut place = crate::swap_tests::place(&rules, 2);
        let building = add_building(&rules, &mut place, "farm", 1);
        for owner in 0..2 {
            own(&mut place, building, owner, 1);
            let pop = &mut place.pops[owner];
            pop.stock.fill(0);
            pop.stock[feathers] = 5;
            pop.workers = 1;
            pop.dependents = 0;
            pop.cells = crate::population::Population::default();
            pop.consumption.hearth_milli = 7300;
        }
        place.buildings[building].units = 100;
        place.buildings[building].method_levels[method] = 1;
        place.buildings[building]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        place.buildings[building]
            .recipe_state
            .pantry_milli
            .insert("cow_milk".into(), 1_000_000);
        place.buildings[building]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1_000_000);
        let snapshots = |place: &PlaceState| {
            let orders = crate::daily_market_orders(&rules, place).unwrap();
            let book = Book::new(&rules, place, &place.prices_milli).unwrap();
            let rows = book.funded.unwrap();
            let funded: Vec<_> = rows
                .iter()
                .map(|items| {
                    items
                        .iter()
                        .filter(|row| {
                            row.destination
                                == crate::budget::Destination::BuildingInput {
                                    building,
                                    good: hardwood,
                                }
                        })
                        .map(|row| row.funded)
                        .sum::<u128>()
                })
                .collect();
            (orders.buy_units[hardwood], funded)
        };
        assert_eq!(snapshots(&place), (0, vec![0, 0]));
        place.pops[1].stock[feathers] = 12;
        assert_eq!(snapshots(&place), (1, vec![0, 1]));
    }

    #[test]
    fn ck454_herd_and_input_share_the_same_tier_at_both_snapshots() {
        use crate::swap_tests::{add_building, cattle_farm, own};
        let mut rules = herd_rules();
        let cattle = good(&rules, "cattle");
        let hardwood = good(&rules, "hardwood");
        let feathers = good(&rules, "feathers");
        rules.goods[cattle].base_price = 10;
        rules.goods[hardwood].base_price = 10;
        rules.goods[feathers].base_price = 1;
        let farm = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .unwrap();
        let method = farm
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        farm.methods[method].recipes[0].work_milli = 366_000;
        farm.methods[method].recipes[0].extra_inputs.clear();
        let mut place = crate::swap_tests::place(&rules, 1);
        let herd = cattle_farm(&rules, &mut place, 6, &[(0, 1)]);
        let building = add_building(&rules, &mut place, "farm", 1);
        own(&mut place, building, 0, 1);
        place.pops[0].stock.fill(0);
        place.pops[0].stock[feathers] = 10;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].cells = crate::population::Population::default();
        place.pops[0].consumption.hearth_milli = 7300;
        place.buildings[building].units = 100;
        place.buildings[building].method_levels[method] = 1;
        place.buildings[building]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        place.buildings[building]
            .recipe_state
            .pantry_milli
            .insert("cow_milk".into(), 1_000_000);
        place.buildings[building]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1_000_000);
        place.buildings[herd]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 1_000_000);
        let snapshots = |place: &PlaceState| {
            let orders = crate::daily_market_orders(&rules, place).unwrap();
            let book = Book::new(&rules, place, &place.prices_milli).unwrap();
            let rows = &book.funded.as_ref().unwrap()[0];
            let funded = |destination| {
                rows.iter()
                    .filter(|row| row.destination == destination)
                    .map(|row| row.funded)
                    .sum::<u128>()
            };
            (
                orders.buy_units[cattle],
                orders.buy_units[hardwood],
                funded(crate::budget::Destination::Herd {
                    building: herd,
                    species: 0,
                    good: cattle,
                }),
                funded(crate::budget::Destination::BuildingInput {
                    building,
                    good: hardwood,
                }),
            )
        };
        assert_eq!(snapshots(&place), (0, 0, 0, 0));
        place.pops[0].stock[feathers] = 20;
        assert_eq!(snapshots(&place), (1, 1, 1, 1));
    }

    #[test]
    fn ck462_price_and_exchange_books_share_a_funded_trial() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let fish = good(&rules, "white_fish");
        let wool = good(&rules, "wool");
        place.pops[0].stock[wool] = 1_000_000;
        let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut culture = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        culture[fish].known = false;
        let cultures = BTreeMap::from([(place.pops[0].culture.clone(), culture)]);
        let mut present = vec![false; rules.goods.len()];
        present[fish] = true;
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &present,
        };
        let price_orders =
            crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
        let book =
            Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
        let funded = book.funded.as_ref().unwrap()[0].iter().filter(|row| matches!(row.destination, crate::budget::Destination::Household(good) if good == fish)).map(|row| row.funded).sum::<u128>();
        assert!(funded > 0);
        assert_eq!(price_orders.buy_units[fish], funded);
        assert_eq!(
            book.target[0][fish],
            crate::live_food_targets_cultured(
                &rules,
                &place,
                0,
                &cultures[&place.pops[0].culture],
                &present
            )
            .unwrap()[fish]
        );
    }

    #[test]
    fn ck462_chooser_books_use_saved_day_presence_for_trials() {
        let rules = crate::fixtures::rules();
        let fish = good(&rules, "white_fish");
        let wool = good(&rules, "wool");
        let mut place = crate::fixtures::place(&rules, 2);
        for pop in &mut place.pops {
            pop.stock[fish] = 0;
            pop.stock[wool] = 1_000_000;
        }
        let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut entries = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        entries[fish].known = false;
        let cultures = BTreeMap::from([(place.pops[0].culture.clone(), entries)]);
        let mut present = vec![false; rules.goods.len()];
        let wanted = vec![true; rules.goods.len()];
        let base = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect::<Vec<_>>();
        place
            .market
            .snapshot(&present, &wanted, &base, 365)
            .unwrap();
        let day = place.market.day_presence(rules.goods.len()).unwrap();
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &day,
        };
        assert_eq!(
            place_totals_with_taste(&rules, &place, Some(&taste))
                .unwrap()
                .0[fish],
            0
        );
        assert_eq!(
            trader_view_with_taste(&rules, &place, 0, Some(&taste))
                .unwrap()
                .deficit[fish],
            0
        );
        assert_eq!(
            market_claims_of_others_with_taste(&rules, &place, 0, Some(&taste)).unwrap()[fish],
            0
        );
        present[fish] = true;
        place.market.enter_present(&present, &base).unwrap();
        let saved = place.market.to_bytes().unwrap();
        place.market = crate::good_market::Market::from_bytes(&saved).unwrap();
        assert!(!place.market.day_presence(rules.goods.len()).unwrap()[fish]);
        place
            .market
            .snapshot(&present, &wanted, &base, 365)
            .unwrap();
        let day = place.market.day_presence(rules.goods.len()).unwrap();
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &day,
        };
        assert!(
            place_totals_with_taste(&rules, &place, Some(&taste))
                .unwrap()
                .0[fish]
                > 0
        );
        assert!(
            trader_view_with_taste(&rules, &place, 0, Some(&taste))
                .unwrap()
                .deficit[fish]
                > 0
        );
        assert!(
            market_claims_of_others_with_taste(&rules, &place, 0, Some(&taste)).unwrap()[fish] > 0
        );
    }

    #[test]
    fn ck462_whole_food_trials_agree_at_both_market_snapshots() {
        let mut rules = crate::fixtures::rules();
        let oats = good(&rules, "oats");
        let fish = good(&rules, "white_fish");
        let wool = good(&rules, "wool");
        rules.goods[oats].kcal = 100;
        rules.goods[fish].kcal = 100;
        rules.food_energy.weaned_kcal = 1000;
        rules.food_energy.nursing_kcal = 1000;
        rules.food_energy.forecast_days = 1;
        rules.food_energy.target_min_days = 1;
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([("oats".into(), 600), ("white_fish".into(), 400)]),
        );
        let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut entries = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        entries[fish].known = false;
        for (held, expected_oats) in [(0, 9), (3, 6)] {
            let mut place = crate::fixtures::place(&rules, 1);
            let pop = &mut place.pops[0];
            pop.workers = 0;
            pop.dependents = 1;
            pop.cells = crate::population::Population::default();
            pop.cells.women.infants = 1;
            pop.consumption.luxuries_pm = 1000;
            pop.stock.fill(0);
            pop.stock[oats] = held;
            pop.stock[wool] = 1_000_000;
            let cultures = BTreeMap::from([(pop.culture.clone(), entries.clone())]);
            let mut present = vec![false; rules.goods.len()];
            present[fish] = true;
            let taste = crate::TasteSnapshot {
                cultures: &cultures,
                present: &present,
            };
            let orders =
                crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
            let book = Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste))
                .unwrap();
            assert_eq!(
                (orders.buy_units[oats], orders.buy_units[fish]),
                (expected_oats, 1)
            );
            assert_eq!(
                (book.position(0, oats).want, book.position(0, fish).want),
                (expected_oats, 1)
            );
        }
    }

    #[test]
    fn class_food_and_trial_share_one_room_at_both_market_snapshots() {
        let mut rules = crate::fixtures::rules();
        let dairy = good(&rules, "buttermilk");
        let fish = good(&rules, "white_fish");
        let wool = good(&rules, "wool");
        rules.goods[dairy].kcal = 100;
        rules.goods[fish].kcal = 100;
        rules.food_energy.weaned_kcal = 1000;
        rules.food_energy.nursing_kcal = 1000;
        rules.food_energy.forecast_days = 1;
        rules.food_energy.target_min_days = 1;
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([("dairy".into(), 600), ("white_fish".into(), 400)]),
        );
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.workers = 0;
        pop.dependents = 1;
        pop.cells = crate::population::Population::default();
        pop.cells.women.infants = 1;
        pop.consumption.luxuries_pm = 1000;
        pop.stock.fill(0);
        pop.stock[wool] = 1_000_000;
        let ids = rules
            .goods
            .iter()
            .map(|good| good.id.clone())
            .collect::<Vec<_>>();
        let mut entries = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        for (index, good) in rules.goods.iter().enumerate() {
            if good.category_supplied("dairy", 1) > 0 {
                entries[index].known = index == dairy;
            }
        }
        entries[fish].known = false;
        let cultures = BTreeMap::from([(pop.culture.clone(), entries)]);
        let mut present = vec![false; rules.goods.len()];
        present[fish] = true;
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &present,
        };
        let orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
        let book =
            Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
        assert_eq!((orders.buy_units[dairy], orders.buy_units[fish]), (9, 1));
        assert_eq!(
            (book.position(0, dairy).want, book.position(0, fish).want),
            (9, 1)
        );
    }

    #[test]
    fn overlapping_diet_entries_place_one_trial_in_both_market_books() {
        let mut rules = crate::fixtures::rules();
        let cow = good(&rules, "cow_milk");
        let wool = good(&rules, "wool");
        rules.food_energy.weaned_kcal = 10_000;
        rules.food_energy.nursing_kcal = 10_000;
        rules.food_energy.forecast_days = 1;
        rules.food_energy.target_min_days = 1;
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([
                ("oats".into(), 600),
                ("cow_milk".into(), 100),
                ("milk".into(), 100),
                ("dairy".into(), 200),
            ]),
        );
        let ids = rules
            .goods
            .iter()
            .map(|good| good.id.clone())
            .collect::<Vec<_>>();
        let mut entries = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        entries[cow].known = false;
        for held in [0, 1] {
            let mut place = crate::fixtures::place(&rules, 1);
            let pop = &mut place.pops[0];
            pop.workers = 0;
            pop.dependents = 1;
            pop.cells = crate::population::Population::default();
            pop.cells.women.infants = 1;
            pop.consumption.luxuries_pm = 1000;
            pop.stock.fill(0);
            pop.stock[cow] = held;
            pop.stock[wool] = 1_000_000;
            let cultures = BTreeMap::from([(pop.culture.clone(), entries.clone())]);
            let mut present = vec![false; rules.goods.len()];
            present[cow] = true;
            let taste = crate::TasteSnapshot {
                cultures: &cultures,
                present: &present,
            };
            let orders =
                crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
            let book = Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste))
                .unwrap();
            let expected = u128::from(held == 0);
            assert_eq!(orders.buy_units[cow], expected);
            assert_eq!(book.position(0, cow).want, expected);
            let other_kcal: u128 = rules
                .goods
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != cow)
                .map(|(index, good)| orders.buy_units[index] * u128::from(good.kcal))
                .sum();
            assert!(other_kcal <= 7000);
        }
    }

    #[test]
    fn ck462_partial_trial_and_heat_are_prorated_in_both_books() {
        let mut rules = crate::fixtures::rules();
        let oats = good(&rules, "oats");
        let fish = good(&rules, "white_fish");
        let wool = good(&rules, "wool");
        let (fuel_good, supply) = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, good)| {
                let supply = good.category_supplied("fuel", 1);
                (supply > 0).then_some((i, supply))
            })
            .min_by(|(a, sa), (b, sb)| {
                (u128::from(rules.goods[*a].base_price) * *sb)
                    .cmp(&(u128::from(rules.goods[*b].base_price) * *sa))
            })
            .unwrap();
        let fuel_base = rules.goods[fuel_good].base_price;
        rules.goods[oats].kcal = 100;
        rules.goods[fish].kcal = 100;
        rules.goods[fish].base_price = fuel_base * 10;
        rules.goods[wool].base_price = fuel_base;
        rules.food_energy.weaned_kcal = 1000;
        rules.food_energy.nursing_kcal = 1000;
        rules.food_energy.forecast_days = 1;
        rules.food_energy.target_min_days = 1;
        rules.food_near_pm = 1000;
        rules.fuel_near_pm = 1000;
        rules
            .pop_types
            .iter_mut()
            .find(|kind| kind.id == "peasant")
            .unwrap()
            .fuel_need_milli_day = 1_000_000;
        rules.diet_profiles.insert(
            "peasant".into(),
            BTreeMap::from([("oats".into(), 600), ("white_fish".into(), 400)]),
        );
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.workers = 0;
        pop.dependents = 1;
        pop.cells = crate::population::Population::default();
        pop.cells.women.infants = 1;
        pop.consumption.luxuries_pm = 1000;
        pop.stock.fill(0);
        pop.stock[oats] = 9;
        pop.stock[wool] = 10;
        let heat = fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap();
        place.pops[0].consumption.hearth_milli = u64::try_from(heat - 10 * supply).unwrap();
        let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut entries = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        entries[fish].known = false;
        let cultures = BTreeMap::from([(place.pops[0].culture.clone(), entries)]);
        let mut present = vec![false; rules.goods.len()];
        present[fish] = true;
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &present,
        };
        let orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
        let book =
            Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
        let rows = &book.funded.as_ref().unwrap()[0];
        let trial = rows.iter().find(|row| matches!(row.destination, crate::budget::Destination::Household(g) if g == fish)).unwrap();
        let heat = rows
            .iter()
            .find(|row| matches!(row.destination, crate::budget::Destination::Fuel))
            .unwrap();
        assert_eq!(
            (trial.funded, trial.funded_value),
            (0, u128::from(fuel_base) * 5_000)
        );
        assert_eq!(
            (heat.funded, heat.funded_value),
            (5 * supply, u128::from(fuel_base) * 5_000)
        );
        assert_eq!(orders.buy_units[fish], 0);
        assert_eq!(orders.buy_units[fuel_good], 5);
        assert_eq!(book.position(0, fish).want, 0);
        assert_eq!(book.position(0, fuel_good).want, 5);
    }

    #[test]
    fn ck462_visitor_introduces_a_trial_comfort_good_to_the_price_step_and_exchange() {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let herbs = good(&rules, "herbs");
        let fish = good(&rules, "white_fish");
        state
            .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        state.places[1].buildings.clear();
        for pop in &mut state.places[1].pops {
            pop.stock[herbs] = 0;
            pop.consumption.pantry_kcal[herbs] = 0;
        }
        spare(&rules, &mut state.places[1], 1, "white_fish", 1000);
        let culture = state.places[1].pops[1].culture.clone();
        let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut entries = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        entries[herbs].known = false;
        state.culture_goods.insert(culture.clone(), entries);
        let trip = &mut state.places[0].trade.expeditions[0];
        trip.cargo[herbs] = 1000;
        trip.plan.wanted[fish] = 1000;
        let now = hours(at(10, 12));
        let mut markets: Vec<_> = state
            .places
            .iter()
            .map(|place| place.market.clone())
            .collect();
        crate::good_market::advance_markets(&rules, &state, &mut markets, now).unwrap();
        for (place, market) in state.places.iter_mut().zip(markets) {
            place.market = market;
        }
        let base = rules.goods[herbs].base_price * 1000;
        assert_eq!(
            state.places[1].market.0[&u32::try_from(herbs).unwrap()].price_milli,
            base
        );
        let opening: Vec<_> = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect();
        crate::update_daily_prices_at(&rules, &mut state, now).unwrap();
        let orders = state.places[1].last_market_orders.as_ref().unwrap();
        assert!(orders.buy_units[herbs] > 0);
        assert_eq!(
            orders.sell_units[herbs], 0,
            "visitors do not sell in the price step"
        );
        assert!(state.places[1].prices_milli[herbs] > base);
        run_noon_exchange(&rules, &mut state, &opening, &BTreeMap::new(), now).unwrap();
        assert!(
            state.places[0].trade.expeditions[0].cargo[fish] > 0,
            "the visitor was paid"
        );
        assert!(state.places[1].pops.iter().any(|pop| pop.stock[herbs] > 0));
        crate::run_daily_consumption(&rules, &mut state, at(10, 12)).unwrap();
        assert!(state.culture_goods[&culture][herbs].used_year > 0);
    }

    #[test]
    fn free_unsold_food_follows_raw_need_without_spending_buy_orders() {
        let rules = crate::swap_tests::rules();
        let fish = good(&rules, "white_fish");
        let wool = good(&rules, "wool");
        for with_surplus in [false, true] {
            let mut place = crate::swap_tests::place(&rules, 1);
            place.pops[0].stock.fill(0);
            if with_surplus {
                place.pops[0].stock[wool] = 10_000;
            }
            let opening = place.prices_milli.clone();
            let mut day = PlaceDay::new_with(&rules, &place, &opening, vec![]).unwrap();
            let funded = |book: &Book| {
                book.funded.as_ref().unwrap()[0]
                    .iter()
                    .map(|row| (row.destination, row.funded, row.funded_value))
                    .collect::<Vec<_>>()
            };
            let before = funded(&day.book);
            if with_surplus {
                assert!(before.iter().any(|row| row.1 > 0));
            } else {
                assert!(before.iter().all(|row| row.1 == 0));
                assert_eq!(day.book.position(0, fish).want, 0);
            }
            assert!(day.book.raw_position(0, fish).want >= 3);
            let exchange = Exchange {
                estate_locks: None,
                rules: &rules,
                house: None,
            };
            assert_eq!(
                day.give_unsold(&exchange, &mut place, fish, 3, 0).unwrap(),
                (0, 0)
            );
            assert_eq!(place.pops[0].stock[fish], 3);
            assert_eq!(funded(&day.book), before, "a gift spends no funded rows");
        }
    }

    #[test]
    fn visitor_gives_unsold_food_to_a_resident_with_no_surplus() {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let fish = good(&rules, "white_fish");
        state
            .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        let mut visits = take_visits(&rules, &mut state, hours(at(10, 12))).unwrap();
        let place = &mut state.places[1];
        place.buildings.clear();
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        assert_eq!(visits[1].len(), 1);
        visits[1][0].cargo.fill(0);
        visits[1][0].cargo[fish] = 1_000_000;
        let opening = place.prices_milli.clone();
        let day =
            PlaceDay::new_with(&rules, place, &opening, std::mem::take(&mut visits[1])).unwrap();
        assert_eq!(
            day.book.position(0, fish).want,
            0,
            "no surplus means no buy order"
        );
        assert!(day.book.raw_position(0, fish).want > 0);
        let returned = day.finish(&rules, place).unwrap();
        assert!(returned[0].expedition.cargo[fish] < 1_000_000);
        assert!(place.pops[0].stock[fish] > 0, "unsold food was given free");
    }

    /// A pop of the place can start a swap with a waiting expedition, as any pop may start one (r5 3.7), and neither side spends capacity.
    #[test]
    fn a_resident_starts_a_swap_with_a_visitor_and_spends_no_capacity() {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let (barley, fish) = (good(&rules, "barley"), good(&rules, "white_fish"));
        // The destination's third pop wants the visitor's barley and has the fish the visitor wants, with a day's capacity.
        crate::swap_tests::capacity(&mut rules, &mut state.places[1], THIRD, 1_000_000);
        want(&rules, &mut state.places[1], THIRD, "barley", 10);
        spare(&rules, &mut state.places[1], THIRD, "white_fish", 10);
        // The monks, who were the visitor's partners in the other cases, want and hold nothing here.
        state.places[1].pops[1].stock[barley] = target(&rules, &state.places[1], 1, "barley");
        state.places[1].pops[1].stock[fish] = target(&rules, &state.places[1], 1, "white_fish");
        set_price(&rules, &mut state.places[1], "barley", 9);
        set_price(&rules, &mut state.places[1], "white_fish", 10);
        state
            .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        let now = hours(at(10, 12));
        let mut visits = take_visits(&rules, &mut state, now).unwrap();
        let opening = state.places[1].prices_milli.clone();
        let mut day = PlaceDay::new_with(
            &rules,
            &state.places[1],
            &opening,
            std::mem::take(&mut visits[1]),
        )
        .unwrap();
        let capacity_before = day.capacity.clone();
        let exchange = Exchange {
            estate_locks: None,
            rules: &rules,
            house: None,
        };
        let mut place = state.places[1].clone();
        let barley_before = place.pops[THIRD].stock[barley];
        day.resident_turn_with_visitors(&rules, &mut place, &exchange, THIRD, barley, false)
            .unwrap();
        assert!(
            day.visitors[0].received[fish] > 0,
            "the visitor received fish from the resident's turn"
        );
        assert!(
            place.pops[THIRD].stock[barley] > barley_before,
            "and the resident its barley"
        );
        assert_eq!(
            day.capacity, capacity_before,
            "no capacity was spent on either side"
        );
        let _ = BTreeMap::<u8, u8>::new();
    }

    /// Builds the day at the destination with one barley aboard the visitor, a barley worth 10 and a fish 11: the visitor cannot start a
    /// swap (its one barley is worth less than the one fish it would take, and two would be more than it has), but a resident that
    /// gives a fish worth 11 for the barley worth 10 loses under a tenth, which it may.
    fn rounding_day() -> (Rules, EconomyState, PlaceDay, usize, usize) {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let (barley, fish) = (good(&rules, "barley"), good(&rules, "white_fish"));
        crate::swap_tests::capacity(&mut rules, &mut state.places[1], THIRD, 1_000_000);
        want(&rules, &mut state.places[1], THIRD, "barley", 10);
        spare(&rules, &mut state.places[1], THIRD, "white_fish", 10);
        state.places[1].pops[1].stock[barley] = target(&rules, &state.places[1], 1, "barley");
        state.places[1].pops[1].stock[fish] = target(&rules, &state.places[1], 1, "white_fish");
        set_price(&rules, &mut state.places[1], "barley", 10);
        set_price(&rules, &mut state.places[1], "white_fish", 11);
        let mut plan = the_plan(&rules, 6, 5);
        plan.cargo[barley] = 1;
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        let mut visits = take_visits(&rules, &mut state, hours(at(10, 12))).unwrap();
        let opening = state.places[1].prices_milli.clone();
        let day = PlaceDay::new_with(
            &rules,
            &state.places[1],
            &opening,
            std::mem::take(&mut visits[1]),
        )
        .unwrap();
        (rules, state, day, barley, fish)
    }

    /// The ten-for-nine case: where the visitor cannot start a swap at the loss limit a resident can, and one whose capacity is used up
    /// still tries the visitors (they spend none), while a pop that owns nothing has no turn at all (r5 3.7, T30).
    #[test]
    fn a_resident_starts_where_the_visitor_cannot_and_one_with_no_capacity_left_still_tries_visitors()
     {
        for (owns, used_up, traded) in [
            (true, false, true),
            (true, true, true),
            (false, false, false),
        ] {
            let (rules, state, mut day, barley, fish) = rounding_day();
            let mut place = state.places[1].clone();
            day.owns[THIRD] = owns;
            if used_up {
                day.capacity[THIRD] = 0;
            }
            // The monks are the only other pop that wants the barley, and they cannot start; the visitor's own turn finds no pair.
            day.visitor_pass(
                &rules,
                &mut place,
                &Exchange {
                    estate_locks: None,
                    rules: &rules,
                    house: None,
                },
                false,
            )
            .unwrap();
            assert_eq!(
                day.visitors[0].received[fish], 0,
                "the visitor cannot start this one"
            );
            day.local_pass(&rules, &mut place, false).unwrap();
            assert_eq!(
                day.visitors[0].received[fish] > 0,
                traded,
                "owns {owns}, used up {used_up}"
            );
            if traded {
                assert_eq!(day.visitors[0].received[fish], 1);
                assert_eq!(day.visitors[0].cargo[barley], 0);
            }
        }
    }
}

#[cfg(test)]
mod estate_exchange_tests {
    use super::*;

    #[test]
    fn market_orders_exclude_held_stock_without_changing_physical_storage() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        place.pops[0].stock[oats] = 1_000_000;
        let mut holds = crate::contracts::ContractBook::default();
        holds.capture_estate(&place, 0).unwrap();
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &holds).unwrap();
        let supply = locks.supply_view(&place).unwrap();
        let unreserved =
            crate::daily_market_orders_with_views(&rules, &place, &place, None).unwrap();
        let reserved =
            crate::daily_market_orders_with_views(&rules, &place, &supply, None).unwrap();
        assert!(unreserved.sell_units[oats] > 0);
        assert_eq!(reserved.sell_units[oats], 0);
        let (_, unrestricted_offers) = place_totals_with_taste(&rules, &place, None).unwrap();
        let (_, locked_offers) = place_totals_with_locks(&rules, &place, None, &locks).unwrap();
        let trader = trader_view_with_locks(&rules, &place, 0, None, &locks).unwrap();
        assert!(unrestricted_offers[oats] > 0);
        assert_eq!(locked_offers[oats], 0);
        assert_eq!(trader.spare[oats], 0);
        assert_eq!(place.pops[0].stock[oats], 1_000_000);
    }

    #[test]
    fn fuel_refresh_excludes_reserved_personal_stock() {
        let rules = crate::fixtures::rules();
        let peat = crate::fixtures::good(&rules, "peat");
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        place.pops[0].stock[peat] = 10;
        let mut holds = crate::contracts::ContractBook::default();
        holds.capture_estate(&place, 0).unwrap();
        place.pops[0].stock[peat] += 3;
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &holds).unwrap();
        let supply = locks.supply_view(&place).unwrap();
        let mut actual = Book::new_with_views(
            &rules,
            &place,
            &supply,
            &place.prices_milli,
            &[],
            None,
            Some(&locks),
        )
        .unwrap();
        let expected = Book::new(&rules, &supply, &place.prices_milli).unwrap();
        actual
            .refresh_fuel(&rules, &place, 0, Some(&locks))
            .unwrap();
        assert_eq!(actual.fuel[0], expected.fuel[0]);
        assert_eq!(place.pops[0].stock[peat], 13);
    }

    #[test]
    fn payment_skips_locked_personal_goods_and_uses_only_unlocked_account() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        place.pops[0].stock[oats] = 4;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 0, oats, 3);
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        crate::swap_tests::account(&mut place, house, 0, oats, 5);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let day = PlaceDay::new_with_locks(
            &rules,
            &place,
            &place.prices_milli,
            Vec::new(),
            None,
            locks.clone(),
        )
        .unwrap();
        assert_eq!(day.book.holding[0][oats], 5);
        assert_eq!(place.pops[0].stock[oats], 4);
        assert_eq!(place.buildings[house].stock[oats], 8);
        let exchange = Exchange {
            rules: &rules,
            house: Some(house),
            estate_locks: Some(&locks),
        };
        exchange.pay(&mut place, 0, oats, 5).unwrap();
        assert_eq!(place.pops[0].stock[oats], 4);
        assert_eq!(place.buildings[house].stock[oats], 3);
        assert_eq!(
            place.buildings[house]
                .storehouse_accounts
                .as_ref()
                .unwrap()
                .pops[0][oats],
            3
        );
        assert!(exchange.pay(&mut place, 0, oats, 1).is_err());
    }
}
