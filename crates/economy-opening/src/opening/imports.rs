//! Stage B, phase 3 of the opening stocks: the goods the pops and buildings had bought in from places that made a surplus (CK-579,
//! design §8).
//!
//! One function, [`import_goods`], called by the opening before cold finalization. It reads a [`StageAHandoff`], asks for goods in the order of
//! §8.2 (the pops through the first three need systems, then the buildings' recipe, structural and upkeep inputs) and ships each ask
//! from the best reachable maker (§8.3), limited by the maker's surplus, the distance, what survives the journey and the room to
//! store it. It changes stocks and the ages of the goods in them, and nothing else.

mod buildings;
mod pops;
mod ship;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::choose::{Party, Ways};
use crate::expedition::{Hours, ratio};
use crate::opening::shipped_parties;
use crate::opening_replay::StageAHandoff;
use crate::salt_asks::salt_reach;
use crate::{DataError, EconomyState, PlaceState, Rules, missing_data};

fn error(problem: &str) -> DataError {
    missing_data("opening.imports".into(), problem)
}

/// What the imports did, by good in rules order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Units the pops received and the pops that received any.
    pub goods: Vec<(u64, u64)>,
    /// Units the buildings received and the buildings that received any (a building that received a good for two purposes counts once).
    pub building_goods: Vec<(u64, u64)>,
    /// Units dispatched by the makers.
    pub dispatched: Vec<u64>,
    /// Units lost on the way.
    pub lost: Vec<u64>,
    /// What each place may still send at the end, by place and good.
    pub budget_left: Vec<Vec<u64>>,
}

/// The state of one run: the makers' budgets, the counts and the report being made.
struct Run<'a> {
    rules: &'a Rules,
    handoff: &'a StageAHandoff,
    seed: u64,
    parties: Vec<Party>,
    /// The planner's price vector for a building's walk: base prices.
    prices: Vec<u64>,
    /// What each place may still send, by place and good.
    budget: Vec<Vec<u64>>,
    /// Units accepted into each place, by place and good.
    accepted: Vec<Vec<u64>>,
    report: ImportReport,
    pop_receivers: Vec<BTreeSet<(usize, usize)>>,
    building_receivers: Vec<BTreeSet<(usize, usize)>>,
}

/// One place's asks: the farthest clipped time at which anything is given, and the clipped hours to each maker, asked once.
struct Home {
    place: usize,
    farthest: Option<Hours>,
    clipped: BTreeMap<usize, Option<Hours>>,
}

/// The travel limit of a building that is asked for: the greatest limit among its owners, or the peasants' if it has none. `None`
/// when it is not asked for (§8.2 system 4) or no limit applies.
fn building_limit(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
) -> Result<Option<u64>, DataError> {
    let building = &place.buildings[index];
    let asked = !building.abandoned
        && (!building.level_records.is_empty()
            || (building.levels > 0
                && (building.storehouse_accounts.is_some() || building.storage.is_some())));
    if !asked {
        return Ok(None);
    }
    let (shares, _) = crate::owner_shares_readonly(place, index)?;
    let owners: Vec<u64> = shares
        .iter()
        .zip(&place.pops)
        .filter(|(share, _)| **share > 0)
        .filter_map(|(_, pop)| rules.expedition.limit_hours.get(&pop.kind).copied())
        .collect();
    if shares.iter().any(|share| *share > 0) {
        return Ok(owners.into_iter().max());
    }
    Ok(rules.expedition.limit_hours.get("peasant").copied())
}

/// The refusals of §8's first paragraph and the handoff's fit: nothing is changed when the inputs fail.
fn check_inputs(
    rules: &Rules,
    state: &EconomyState,
    handoff: &StageAHandoff,
) -> Result<(), DataError> {
    handoff.validate_for_state(rules, state)?;
    let goods = rules.goods.len();
    for place in &state.places {
        if place.prices_milli.len() != goods
            || place.month_opening_prices_milli.len() != goods
            || place.price_drift_carries.len() != goods
        {
            return Err(error("a place's derived prices are not filled"));
        }
        if place.pops.iter().any(|pop| pop.stock.len() != goods)
            || place
                .buildings
                .iter()
                .any(|building| building.stock.len() != goods)
        {
            return Err(error("a stock is not as long as the goods"));
        }
    }
    Ok(())
}

/// The physical units of each good at a place: its pops' stocks and its buildings', each unit once.
fn physical(rules: &Rules, place: &PlaceState) -> Result<Vec<u64>, DataError> {
    let mut total = vec![0_u64; rules.goods.len()];
    let mut add = |stock: &[u64]| -> Result<(), DataError> {
        for (sum, amount) in total.iter_mut().zip(stock) {
            *sum = sum
                .checked_add(*amount)
                .ok_or_else(|| error("stock overflow"))?;
        }
        Ok(())
    };
    for pop in &place.pops {
        add(&pop.stock)?;
    }
    for building in &place.buildings {
        if let Some(accounts) = &building.storehouse_accounts {
            add(&crate::storehouse_physical_stock_checked(rules, accounts)?)?;
        } else {
            add(&building.stock)?;
        }
    }
    Ok(total)
}

/// Estimate what the pops and buildings had bought in before the start, and put it in their stores.
///
/// `handoff` must be Stage A's for `state`: the current rule version, the same places in the same order and vectors as long as the
/// goods; every place's derived price vectors must be filled. Anything else is refused and nothing is changed. `ways` gives the
/// clipped hours between places. The result is determined by the inputs and `seed`.
///
/// It changes the stock and age of non-herd goods in pops and buildings, the storehouse accounts with their ages, and the
/// storehouse's physical stock, and nothing else.
///
/// # Errors
/// Returns a data error for inputs that fail the checks above, for invalid rules or state, for a network that cannot be searched, or
/// when the units accepted do not account for the change in a place's stock or a shipment's units for its dispatch.
pub fn import_goods(
    rules: &Rules,
    state: &mut EconomyState,
    handoff: &StageAHandoff,
    ways: &mut dyn Ways,
    seed: u64,
) -> Result<ImportReport, DataError> {
    check_inputs(rules, state, handoff)?;
    let goods = rules.goods.len();
    let before = state
        .places
        .iter()
        .map(|place| physical(rules, place))
        .collect::<Result<Vec<_>, _>>()?;
    let prices = rules
        .goods
        .iter()
        .map(|good| {
            good.base_price
                .checked_mul(1000)
                .ok_or_else(|| error("price overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut run = Run {
        rules,
        handoff,
        seed,
        parties: shipped_parties(rules),
        prices,
        budget: handoff
            .places
            .iter()
            .map(|place| place.export_surplus.clone())
            .collect(),
        accepted: vec![vec![0; goods]; state.places.len()],
        report: ImportReport {
            goods: vec![(0, 0); goods],
            building_goods: vec![(0, 0); goods],
            dispatched: vec![0; goods],
            lost: vec![0; goods],
            budget_left: Vec::new(),
        },
        pop_receivers: vec![BTreeSet::new(); goods],
        building_receivers: vec![BTreeSet::new(); goods],
    };
    for place in 0..state.places.len() {
        let limits = (0..state.places[place].buildings.len())
            .map(|index| building_limit(rules, &state.places[place], index))
            .collect::<Result<Vec<_>, _>>()?;
        let mut home = Home {
            place,
            farthest: farthest(rules, &state.places[place], &limits),
            clipped: BTreeMap::new(),
        };
        pops::ask(&mut run, &mut home, state, ways)?;
        buildings::ask(&mut run, &mut home, state, ways, &limits)?;
    }
    run.finish(state, &before)
}

/// The greatest clipped one-way time at which any pop or building of a place is given a positive share: `floor(1000 - reach * t /
/// limit)` is positive for `t` at most `999 * limit / reach`, for the greatest of the pops' salt reach and the limits of the buildings asked for.
fn farthest(rules: &Rules, place: &PlaceState, limits: &[Option<u64>]) -> Option<Hours> {
    let reach = rules.expedition.opening.reach_pm;
    if reach == 0 {
        return None;
    }
    place
        .pops
        .iter()
        // Every home asks for its table salt as far as the salt reach (CK-787).
        .filter_map(|_| salt_reach(rules))
        .chain(limits.iter().flatten().copied())
        .max()
        .map(|limit| ratio(999 * u128::from(limit), u128::from(reach)))
}

impl Run<'_> {
    /// Check the count of §10.1 item 2 and make the report.
    fn finish(
        mut self,
        state: &EconomyState,
        before: &[Vec<u64>],
    ) -> Result<ImportReport, DataError> {
        for (place, (was, added)) in state.places.iter().zip(before.iter().zip(&self.accepted)) {
            let now = physical(self.rules, place)?;
            for good in 0..self.rules.goods.len() {
                let expected = was[good]
                    .checked_add(added[good])
                    .ok_or_else(|| error("stock overflow"))?;
                if now[good] != expected {
                    return Err(error(
                        "a place's stock is not its stock before plus the units accepted",
                    ));
                }
            }
        }
        for good in 0..self.rules.goods.len() {
            let accepted: u64 = self.accepted.iter().map(|place| place[good]).sum();
            if self.report.dispatched[good] != accepted + self.report.lost[good] {
                return Err(error(
                    "the units dispatched are not those accepted and lost",
                ));
            }
            self.report.goods[good].1 = u64::try_from(self.pop_receivers[good].len())
                .map_err(|_| error("recipient count overflow"))?;
            self.report.building_goods[good].1 = u64::try_from(self.building_receivers[good].len())
                .map_err(|_| error("recipient count overflow"))?;
        }
        self.report.budget_left = self.budget;
        Ok(self.report)
    }
}
