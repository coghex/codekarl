//! The whole-world Stage A transaction and its checkpoint.

use std::collections::BTreeSet;

use rayon::prelude::*;

use super::{
    DataError, Date, LandCounts, OPENING_STOCKS_RULE_VERSION, PlaceLedger, PlaceState, Rules,
    StageAHandoff, StageAPlace, add, compute_protection, error, recipes, replay_place_inner,
    stock_rows,
};
use crate::{EconomyState, spoilage::Ages, trade_data::expedition::species_of};

/// One place's structural replay inputs, in scenario place order.
#[derive(Clone, Debug)]
pub struct StageAInput<'a> {
    /// The place these inputs belong to.
    pub place_id: &'a str,
    /// Land used by the place's historical production.
    pub land: &'a LandCounts,
    /// The place's latitude in ten-thousandths of a degree, north positive.
    pub latitude_e4: i32,
}

/// Replay the preceding year twice for all places, the second time on the goods the first left (CK-788), and commit Stage A only when all
/// places and their final ledgers have passed validation. The inputs must name
/// exactly the places in the state's order. Uses the current Rayon pool.
///
/// # Errors
/// Rejects dirty structural holdings, mismatched inputs,
/// replay or checkpoint validation failures, or an unbalanced ledger.
pub fn replay_world(
    rules: &Rules,
    state: &mut EconomyState,
    start: Date,
    inputs: &[StageAInput<'_>],
) -> Result<(StageAHandoff, Vec<PlaceLedger>), DataError> {
    if inputs.len() != state.places.len() {
        return Err(error("Stage A inputs do not match the places"));
    }
    let mut ids = BTreeSet::new();
    for (place, input) in state.places.iter().zip(inputs) {
        if input.place_id != place.id || !ids.insert(input.place_id) {
            return Err(error("Stage A inputs do not match place order"));
        }
        validate_structural_place(rules, place)?;
    }
    crate::validate_food_state(rules, state)?;
    crate::validate_fuel_state(rules, state)?;
    // The common ground is shared once among the opening's herds, and each place then uses no more than its part (CK-880).
    let lands = inputs
        .iter()
        .map(|input| (input.place_id.to_owned(), input.land.clone()));
    let common = crate::common_grazing::year_before(rules, &state.places, &lands.collect(), start)?;
    let mut next = state.clone();
    // Collect even the errors in indexed order so the same place reports first
    // regardless of completion order. No worker owns a piece of the live state.
    let results: Vec<_> = next
        .places
        .par_iter_mut()
        .zip(inputs.par_iter().zip(&common))
        .map(|(place, (input, common))| finish_place(rules, place, input, common, start))
        .collect();
    let (places, ends): (Vec<_>, Vec<_>) = results
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    let (ledgers, herds): (Vec<_>, Vec<_>) = ends.into_iter().unzip();
    crate::validate_food_state(rules, &next)?;
    crate::validate_fuel_state(rules, &next)?;
    state.places = next.places;
    Ok((
        StageAHandoff {
            rule_version: OPENING_STOCKS_RULE_VERSION,
            places,
            staffing: Vec::new(),
            herds: herds.concat(),
        },
        ledgers,
    ))
}

fn clean_stock(rules: &Rules, stock: &[u64], ages: &Ages) -> bool {
    stock.len() == rules.goods.len()
        && ages.valid_for(stock)
        && stock
            .iter()
            .enumerate()
            .all(|(g, &units)| species_of(rules, g).is_some() || units == 0)
}

fn validate_structural_place(rules: &Rules, place: &PlaceState) -> Result<(), DataError> {
    validate_holdings(rules, place)?;
    let zero_counters = crate::MonthlyCounters::for_goods(rules.goods.len());
    let clean_counters = |current: &crate::MonthlyCounters| {
        *current == crate::MonthlyCounters::default() || *current == zero_counters
    };
    if !clean_counters(&place.counters.current) {
        return Err(error("Stage A needs clean place counters"));
    }
    for pop in &place.pops {
        if !clean_stock(rules, &pop.stock, &pop.consumption.stock_spoilage)
            || pop.consumption.hearth_milli != 0
            || pop.consumption.night_soil_kcal != 0
            || !pop.consumption.open_feed.is_empty()
            || pop.clothing_state.balance_tenths != 0
            || !clean_counters(&pop.counters.current)
            || pop
                .consumption
                .ticking_carries
                .iter()
                .any(|&carry| carry != 0)
            || pop.consumption.food_out_history != crate::food_energy::FoodHistory::default()
        {
            return Err(error("Stage A needs clean structural pop holdings"));
        }
    }
    for building in &place.buildings {
        let recipe = &building.recipe_state;
        if !clean_stock(rules, &building.stock, &recipe.stock_spoilage)
            || !building.monthly_make.is_empty()
            || building.last_made.iter().any(|&units| units != 0)
            || building.current_made.iter().any(|&units| units != 0)
            || !building.wage_arrears.is_empty()
            || !building.wage_current.is_empty()
            || !recipe.drying.is_empty()
            || !recipe.conditions.is_empty()
            || recipe.church_light != 0
            || !recipe.eaten_early.is_empty()
            || !recipe.open_feed.is_empty()
        {
            return Err(error("Stage A needs clean structural building holdings"));
        }
        if let Some(accounts) = &building.storehouse_accounts {
            if !clean_stock(rules, &accounts.communal, &recipe.communal_spoilage) {
                return Err(error("Stage A needs a clean communal account"));
            }
            for (index, stock) in accounts.pops.iter().enumerate() {
                let key = u32::try_from(index).map_err(|_| error("pop index exceeds u32"))?;
                let empty = Ages::default();
                let ages = recipe.account_spoilage.get(&key).unwrap_or(&empty);
                if !clean_stock(rules, stock, ages) {
                    return Err(error("Stage A needs clean personal accounts"));
                }
            }
        }
    }
    Ok(())
}

/// Checks that every store of a place agrees with the ages of its goods.
///
/// # Errors
/// Returns an error that names what does not agree.
pub fn validate_holdings(rules: &Rules, place: &PlaceState) -> Result<(), DataError> {
    for pop in &place.pops {
        if pop.stock.len() != rules.goods.len()
            || !pop.consumption.stock_spoilage.valid_for(&pop.stock)
            || pop.consumption.pantry_kcal.iter().any(|&kcal| kcal != 0)
            || !pop.consumption.pantry_spoilage.is_empty()
            || pop.clothing_state.condition_pm > 1000
        {
            return Err(error("Stage A: invalid saved pop holding"));
        }
    }
    for building in &place.buildings {
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| error("Stage A: unknown building"))?;
        let recipe = &building.recipe_state;
        if building.stock.len() != rules.goods.len()
            || !recipe.pantry_milli.is_empty()
            || !recipe.pantry_fractions.is_empty()
            || !crate::spoilage::no_opened_input_ages(recipe)
        {
            return Err(error("Stage A: invalid saved building holding"));
        }
        if let Some(accounts) = &building.storehouse_accounts
            && (accounts.pops.len() != place.pops.len()
                || crate::storehouse_physical_stock_checked(rules, accounts)? != building.stock)
        {
            return Err(error("Stage A: storehouse stock disagrees with accounts"));
        }
        crate::check_recipe_state(rules, definition, building, &place.id)
            .map_err(|problem| error(&problem))?;
    }
    Ok(())
}

fn finish_place(
    rules: &Rules,
    place: &mut PlaceState,
    input: &StageAInput<'_>,
    common: &crate::common_grazing::Year,
    start: Date,
) -> Result<(StageAPlace, (PlaceLedger, Vec<String>)), DataError> {
    place.now =
        ck_sim::GameTime::from_date(start).map_err(|_| error("Stage A: invalid start date"))?;
    // The first time begins with empty stores. Only the goods it leaves go on to the second (CK-788).
    let mut first = place.clone();
    let mut left = replay_place_inner(
        rules,
        &mut first,
        input.land,
        input.latitude_e4,
        common,
        start,
    )?
    .ledger;
    validate_holdings(rules, &first)?;
    left.finish_checkpoint(rules, &first, &vec![0; rules.goods.len()])?;
    carry_goods(rules, &first, place);
    drop(first);
    // The second time is the year before.
    let end = replay_place_inner(rules, place, input.land, input.latitude_e4, common, start)?;
    let mut ledger = end.ledger;
    persist_balances(rules, place, &end.households)?;
    end.food_pay.write(place, &end.food_made)?;
    validate_holdings(rules, place)?;
    ledger.finish_checkpoint(rules, place, &left.end_stock)?;
    let household = recipes::household_need(rules, place, end.degree_hours, |index| {
        let pop = &place.pops[index];
        (
            u128::from(pop.consumption.hearth_milli),
            u128::from(pop.clothing_state.balance_tenths),
        )
    })?;
    let export_surplus = export_surplus(rules, place, &ledger, end.date, &household)?;
    Ok((
        StageAPlace {
            place_id: place.id.clone(),
            gross_produced: ledger.gross_produced.clone(),
            export_surplus,
        },
        (ledger, end.starved),
    ))
}

/// Put one holding's goods and their ages into the same holding of the structural place. Beasts stay as the opening placed them.
fn carry_holding(
    rules: &Rules,
    (left, left_ages): (&[u64], &Ages),
    (stock, ages): (&mut [u64], &mut Ages),
) {
    for (g, (held, &units)) in stock.iter_mut().zip(left).enumerate() {
        if species_of(rules, g).is_none() {
            *held = units;
            if let Ok(key) = u32::try_from(g) {
                ages.set(key, left_ages.get(key));
            }
        }
    }
}

/// Put the goods that a replayed year left in the homes, the stores and the storehouses' accounts, with their ages, into the place as the
/// structural build left it, and what the hungry ate out of the buildings on its last evening, which the next pass of spoilage counts
/// (CK-832). So is the feed that lies open (CK-887). Nothing else of that year is carried: no pay owed, no other opened unit, no balance,
/// no digging, no record (CK-788).
pub fn carry_goods(rules: &Rules, left: &PlaceState, place: &mut PlaceState) {
    for (old, pop) in left.pops.iter().zip(&mut place.pops) {
        carry_holding(
            rules,
            (&old.stock, &old.consumption.stock_spoilage),
            (&mut pop.stock, &mut pop.consumption.stock_spoilage),
        );
        let open = &mut pop.consumption.open_feed;
        open.clone_from(&old.consumption.open_feed);
    }
    for (old, building) in left.buildings.iter().zip(&mut place.buildings) {
        let recipe = &mut building.recipe_state;
        carry_holding(
            rules,
            (&old.stock, &old.recipe_state.stock_spoilage),
            (&mut building.stock, &mut recipe.stock_spoilage),
        );
        recipe.eaten_early.clone_from(&old.recipe_state.eaten_early);
        recipe.open_feed.clone_from(&old.recipe_state.open_feed);
        let (Some(old_accounts), Some(accounts)) =
            (&old.storehouse_accounts, &mut building.storehouse_accounts)
        else {
            continue;
        };
        carry_holding(
            rules,
            (&old_accounts.communal, &old.recipe_state.communal_spoilage),
            (&mut accounts.communal, &mut recipe.communal_spoilage),
        );
        let fresh = Ages::default();
        for ((key, units), account) in (0..).zip(&old_accounts.pops).zip(&mut accounts.pops) {
            let mut ages = recipe.account_spoilage.remove(&key).unwrap_or_default();
            let left_ages = old
                .recipe_state
                .account_spoilage
                .get(&key)
                .unwrap_or(&fresh);
            carry_holding(rules, (units, left_ages), (account, &mut ages));
            if !ages.is_empty() {
                recipe.account_spoilage.insert(key, ages);
            }
        }
    }
}

/// Writes what each home had opened and not yet used up.
///
/// # Errors
/// Returns an error for more than one opened unit.
pub fn persist_balances(
    rules: &Rules,
    place: &mut PlaceState,
    history: &super::Households,
) -> Result<(), DataError> {
    let max_heat = rules
        .goods
        .iter()
        .map(|good| good.category_supplied("fuel", 1))
        .max()
        .unwrap_or(0);
    let max_wear = rules
        .goods
        .iter()
        .map(|good| u128::from(good.clothing_person_days) * 10)
        .max()
        .unwrap_or(0);
    for (pop, history) in place.pops.iter_mut().zip(&history.pops) {
        if (history.hearth != 0 && history.hearth >= max_heat)
            || (history.clothing != 0 && history.clothing >= max_wear)
        {
            return Err(error("Stage A residual exceeds one opened unit"));
        }
        pop.consumption.hearth_milli =
            u64::try_from(history.hearth).map_err(|_| error("hearth overflow"))?;
        pop.clothing_state.balance_tenths =
            u64::try_from(history.clothing).map_err(|_| error("clothing overflow"))?;
        pop.consumption.night_soil_kcal = history.night_soil;
    }
    Ok(())
}

/// What a place can send away of each good it made, after what it keeps for itself.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
pub fn export_surplus(
    rules: &Rules,
    place: &PlaceState,
    ledger: &PlaceLedger,
    date: Date,
    household: &super::Household,
) -> Result<Vec<u64>, DataError> {
    let stock = stock_rows(place)?;
    let protection = compute_protection(rules, place, &stock, date.year, Some(household))?;
    let mut surplus = vec![0; rules.goods.len()];
    for row in protection.free.values() {
        for (g, &units) in row.iter().enumerate() {
            if ledger.gross_produced[g] > 0 {
                add(&mut surplus[g], units)?;
            }
        }
    }
    Ok(surplus)
}
