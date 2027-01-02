//! What is taken from the stock, the work and the spare fuel of a place, and how it is counted.

#[path = "ledger_ops/comfort.rs"]
pub(crate) mod comfort;
#[path = "ledger_ops/food_postings.rs"]
pub(crate) mod food_postings;
#[path = "ledger_ops/herds.rs"]
pub(crate) mod herds;
#[path = "ledger_ops/made_room.rs"]
pub(crate) mod made_room;
#[path = "ledger_ops/night_soil.rs"]
pub(crate) mod night_soil;

#[path = "ledger_ops/open_feed.rs"]
pub(crate) mod open_feed;
use crate::building_records::LevelRecord;
use crate::building_records::{BuildingState, RecipeFraction};
use crate::construction_rules::BuildingType;
use crate::contract_data::Resource;
use crate::contract_data::book::ContractBook;
use crate::core_errors::DataError;
use crate::economy_state::PlaceState;
use crate::household_state::PopState;
use crate::math::largest_remainder;
use crate::method_rules::{Method, Recipe, RecipeInput, salts};
use crate::ownership_shares::resolve_owner_shares;
use crate::rules_data::{Rules, is_home_fuel, is_zero_procurement_recipe_input, missing_data};
use crate::staffed_production::JobPool;
use crate::state_records::fuel::{MorningSpare, SpareFuel, SpareTallow, Taken};
use crate::state_records::supply::{Input, Requirement};
use crate::state_records::{HoldSplit, debit_hold};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::{BigInt, Sign};
use std::collections::BTreeMap;

/// The stock a transaction is entitled to draw under CK-519 §8.1–2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawSource {
    /// Ordinary outflows use unlocked old stock, then unlocked make.
    Ordinary,
    /// A creditor's wage uses unlocked make, then unlocked old stock.
    Creditor,
    /// An owner's wage may use only unlocked make.
    Owner,
}

/// Share surviving locked units across holds in creation order; each hold loses old units first.
/// Returns `None` without mutation if the survivor count or the saved splits are invalid.
pub fn retain_locked(holds: &mut [HoldSplit], survivors: u64) -> Option<()> {
    let weights = holds
        .iter()
        .map(|hold| hold.old.checked_add(hold.made))
        .collect::<Option<Vec<_>>>()?;
    let total = weights
        .iter()
        .try_fold(0_u64, |sum, &weight| sum.checked_add(weight))?;
    if survivors > total {
        return None;
    }
    let shares = largest_remainder(survivors, &weights).ok()?;
    let next = holds
        .iter()
        .zip(weights)
        .zip(shares)
        .map(|((&hold, old_total), keep)| {
            debit_hold(hold, old_total.checked_sub(keep)?).map(|(remaining, _)| remaining)
        })
        .collect::<Option<Vec<_>>>()?;
    holds.copy_from_slice(&next);
    Some(())
}

/// Remove unlocked stock in the source's order, returning `(remaining_stock, remaining_make)`.
///
/// The supplied locks are the saved old and make portions of every estate hold.
/// Returns `None` if the balances are inconsistent or the requested draw is unavailable.
#[must_use]
pub fn draw_unlocked(
    stock: u64,
    made: u64,
    locked_old: u64,
    locked_make: u64,
    requested: u64,
    source: DrawSource,
) -> Option<(u64, u64)> {
    let old = stock.checked_sub(made)?;
    let free_old = old.checked_sub(locked_old)?;
    let free_make = made.checked_sub(locked_make)?;
    let make_taken = match source {
        DrawSource::Ordinary => requested.saturating_sub(free_old),
        DrawSource::Creditor => requested.min(free_make),
        DrawSource::Owner => requested,
    };
    if make_taken > free_make || requested.checked_sub(make_taken)? > free_old {
        return None;
    }
    Some((stock.checked_sub(requested)?, made.checked_sub(make_taken)?))
}

/// Debit a building's stock and saved make together, observing its holds, the workers' part of the food among them. What is taken from under
/// that part is gone from its count (CK-796).
/// A storehouse draw uses its communal account; private accounts are separate.
/// Returns `None` without mutation if the balances or requested draw are invalid.
pub fn debit_building(
    building: &mut BuildingState,
    good: usize,
    amount: u64,
    locked: HoldSplit,
    source: DrawSource,
) -> Option<()> {
    let id = u32::try_from(good).ok()?;
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or_else(
            || building.stock.get(good),
            |accounts| accounts.communal.get(good),
        )
        .copied()?;
    let made = building.monthly_make.get(&id).copied().unwrap_or(0);
    let (remaining, remaining_make) =
        draw_unlocked(physical, made, locked.old, locked.made, amount, source)?;
    let stock = building.stock.get(good)?.checked_sub(amount)?;
    if let Some(accounts) = &mut building.storehouse_accounts {
        *accounts.communal.get_mut(good)? = remaining;
    }
    building.stock[good] = stock;
    let holds = locked.old.checked_add(locked.made)?;
    let before_part = holds.saturating_sub(building.workers_part.counts(id));
    let free = remaining.saturating_sub(before_part);
    building.workers_part.clip(id, free);
    if remaining_make == 0 {
        building.monthly_make.remove(&id);
    } else {
        building.monthly_make.insert(id, remaining_make);
    }
    Some(())
}

/// Calculate a pop's payday claim from its saved effective days and committed job offers.
#[must_use]
pub fn worked_pay(
    worked: &JobDays,
    offers: &BTreeMap<String, u64>,
    building: usize,
    pop: usize,
    month_days: u64,
) -> Option<u64> {
    let building = u32::try_from(building).ok()?;
    let pop = u32::try_from(pop).ok()?;
    let jobs = worked
        .range((building, pop, String::new())..)
        .take_while(|((b, p, _), _)| *b == building && *p == pop)
        .map(|((_, _, job), &days)| (offers.get(job).copied().unwrap_or(0), days))
        .collect::<Vec<_>>();
    crate::wages::monthly_effective_earnings(&jobs, month_days)
}

/// Effective millionth-days, keyed by building, pop and job.
pub type JobDays = BTreeMap<(u32, u32, String), u64>;

/// The men and women of each (building, pop, job) at work this morning: the held crew less the hands away and the labour
/// shifts that are not serving today (CK-459 §2.4: the factor reads the cells of the workers present in the snapshot). A job
/// with no entry is read at its held crew.
pub type PresentCrews = BTreeMap<(u32, u32, String), [u64; 2]>;

/// Attribute exact remaining pooled days to each level after repair takes work.
///
/// # Errors
/// Rejects inconsistent levels, pools, negative staffing or overfilled pools.
pub fn level_staffed_exact(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
) -> Result<Vec<ExactRatio>, DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || {
        missing_data(
            "production.attendance".into(),
            "invalid exact level attribution",
        )
    };
    let zero = R::ZERO;
    if pools.len() != staffed.len() {
        return Err(fail());
    }
    for (pool, days) in pools.iter().zip(staffed) {
        if days < &zero || days > &R::from(pool.places) {
            return Err(fail());
        }
    }
    let mut totals = vec![0_u64; pools.len()];
    let mut result = Vec::with_capacity(building.level_records.len());
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        let mut attributed = zero.clone();
        if !record.paused {
            for job in &method.jobs {
                let index = pools
                    .iter()
                    .position(|pool| pool.job.id == job.id)
                    .ok_or_else(fail)?;
                let places = record.places_of(job.places);
                totals[index] = totals[index].checked_add(places).ok_or_else(fail)?;
                if pools[index].places != 0 {
                    attributed +=
                        &staffed[index] * R::new(places.into(), pools[index].places.into());
                } else if places != 0 || staffed[index] != zero {
                    return Err(fail());
                }
            }
        }
        result.push(attributed);
    }
    if totals
        .iter()
        .zip(pools)
        .any(|(total, pool)| *total != pool.places)
    {
        return Err(fail());
    }
    Ok(result)
}

/// Nothing, as an exact amount.
#[must_use]
#[inline]
pub fn zero() -> ExactRatio {
    ExactRatio::ZERO
}

/// The exact amount of a saved fraction, and zero where none is saved.
///
/// # Errors
/// Returns an error for a fraction that is not in its saved form.
pub fn fraction_value(value: Option<&RecipeFraction>) -> Result<ExactRatio, DataError> {
    let Some(value) = value else {
        return Ok(zero());
    };
    let numerator = BigInt::from_bytes_le(Sign::Plus, &value.numerator);
    let denominator = BigInt::from_bytes_le(Sign::Plus, &value.denominator);
    if numerator <= BigInt::from(0)
        || denominator <= numerator
        || value.numerator.last() == Some(&0)
        || value.denominator.last() == Some(&0)
    {
        return Err(missing_data(
            "recipe.fraction".into(),
            "invalid fractional remainder",
        ));
    }
    let fraction = ExactRatio::new(numerator.clone(), denominator.clone());
    if fraction.numer() != numerator || fraction.denom() != denominator {
        return Err(missing_data(
            "recipe.fraction".into(),
            "fraction is not reduced",
        ));
    }
    Ok(fraction)
}

/// Splits an amount into whole units and the fraction to save, if any is left.
///
/// # Errors
/// Returns an error for an amount below zero, or whole units beyond `u64`.
pub fn split_fraction(value: &ExactRatio) -> Result<(u64, Option<RecipeFraction>), DataError> {
    if value < &zero() {
        return Err(missing_data("recipe.fraction".into(), "negative quantity"));
    }
    let whole = value.to_integer();
    let fraction = value - ExactRatio::from_integer(whole.clone());
    let integer = u64::try_from(whole)
        .map_err(|_| missing_data("recipe.fraction".into(), "quantity overflow"))?;
    if fraction == zero() {
        return Ok((integer, None));
    }
    let (_, numerator) = fraction.numer().to_bytes_le();
    let (_, denominator) = fraction.denom().to_bytes_le();
    Ok((
        integer,
        Some(RecipeFraction {
            numerator,
            denominator,
        }),
    ))
}

/// The working levels that cut carcasses or salt meat and wear tools, in record order. Empty if the building has none.
///
/// # Errors
/// Rejects staffing that does not fit the building.
pub fn cutters(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
) -> Result<Vec<bool>, DataError> {
    let mut cutters = Vec::new();
    for (index, record) in building.level_records.iter().enumerate() {
        let Some(method) = definition.methods.get(record.method as usize) else {
            continue;
        };
        let Some(producer) = method.producer.as_deref().filter(|_| !record.paused) else {
            continue;
        };
        let slowed = cuts_carcasses(method) || salts(method);
        if !slowed || !wears_tools(method, record) {
            continue;
        }
        let days =
            crate::attributed_job_days_exact(definition, building, pools, staffed, producer)?;
        if days[index] > zero() {
            cutters.resize(building.level_records.len(), false);
            cutters[index] = true;
        }
    }
    Ok(cutters)
}

/// Whether a method cuts up carcasses.
#[must_use]
pub fn cuts_carcasses(method: &Method) -> bool {
    method
        .recipes
        .iter()
        .any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
}

/// Whether the work of a level wears tools at all. A day's or a month's wear can still round to nothing.
#[must_use]
#[inline]
pub fn wears_tools(method: &Method, record: &LevelRecord) -> bool {
    let gear = method.gear_annual_milli.get("tools").copied().unwrap_or(0);
    let workers = record.all_places(method).unwrap_or(0);
    workers > 0 && (gear > 0 || (method.worker_tools_milli > 0 && record.ore_factor_pm > 0))
}

/// The places that the building's levels have for work to order, where the rules for forecasts set them apart. Its store was built for
/// them too.
pub(crate) fn places_apart(definition: &BuildingType, building: &BuildingState) -> u128 {
    let levels = definition.methods.iter().zip(&building.method_levels);
    let places = levels.flat_map(|(method, levels)| {
        let jobs = method.apart.iter().flat_map(|real| &real.jobs);
        jobs.map(|job| u128::from(job.places) * u128::from(*levels))
    });
    places.sum()
}

/// The numbers of the levels that work to order.
#[must_use]
pub fn levels(
    definition: &BuildingType,
    building: &BuildingState,
) -> std::collections::BTreeSet<u32> {
    let records = building.level_records.iter();
    records
        .filter(|record| {
            let method = definition.methods.get(record.method as usize);
            method.is_some_and(|method| method.made_to_order.is_some())
        })
        .map(|record| record.number)
        .collect()
}

/// Whether a level of such a method stands at `building` and works.
#[must_use]
pub fn works_on_spare(rules: &Rules, building: &BuildingState) -> bool {
    let definition = rules.buildings.iter().find(|kind| kind.id == building.kind);
    definition.is_some_and(|definition| {
        building.level_records.iter().any(|record| {
            let method = definition.methods.get(record.method as usize);
            !record.paused && method.is_some_and(|method| method.fuel_after_homes)
        })
    })
}

/// Strict per-fuel margin filter (CK-820 rule 10): true when either the rule does not apply or the fuel's heat cost is
/// strictly below the recipe's margin over its primary input.
#[must_use]
pub fn fuel_margin_allows(
    rules: &Rules,
    prices: &[u64],
    method: &Method,
    recipe: &Recipe,
    fuel_index: usize,
) -> bool {
    if !method.fuel_after_homes || !is_zero_procurement_recipe_input(rules, method, &recipe.input) {
        return true;
    }
    let Some(fuel_good) = rules.goods.get(fuel_index) else {
        return false;
    };
    if !is_home_fuel(fuel_good) {
        return false;
    }
    let RecipeInput::Good(primary_id) = &recipe.input else {
        return false;
    };
    let Some(primary_idx) = rules.goods.iter().position(|g| &g.id == primary_id) else {
        return false;
    };
    let Some(fuel_extra) = recipe
        .extra_inputs
        .iter()
        .find(|extra| matches!(&extra.input, RecipeInput::Class(id) if id == "fuel"))
    else {
        return false;
    };
    if recipe.input_denominator == 0 || fuel_extra.quantity.denominator == 0 {
        return false;
    }
    let mut output_value = ExactRatio::ZERO;
    for (out_id, &amount_milli) in &recipe.outputs_milli {
        let Some(out_idx) = rules.goods.iter().position(|g| &g.id == out_id) else {
            return false;
        };
        output_value +=
            ExactRatio::from_signed(i128::from(amount_milli), 1000) * BigInt::from(prices[out_idx]);
    }
    let primary_cost = ExactRatio::from_signed(
        i128::from(recipe.input_units),
        i128::from(recipe.input_denominator),
    ) * BigInt::from(prices[primary_idx]);
    let gap = output_value - primary_cost;
    if gap <= ExactRatio::ZERO {
        return false;
    }
    let quality = method
        .input_quality_pm
        .get(&fuel_good.id)
        .copied()
        .unwrap_or(1000);
    let heat_per_unit = ExactRatio::new(
        BigInt::from(fuel_good.category_supplied("fuel", 1)) * BigInt::from(quality),
        1_000_000.into(),
    );
    if heat_per_unit <= ExactRatio::ZERO {
        return false;
    }
    let heat_needed = ExactRatio::new(
        BigInt::from(fuel_extra.quantity.numerator),
        BigInt::from(fuel_extra.quantity.denominator) * BigInt::from(1000),
    );
    let fuel_cost = (heat_needed / heat_per_unit) * BigInt::from(prices[fuel_index]);
    fuel_cost < gap
}

/// What a method on spare fuel may take of each good that is `available`, in thousandths:
/// of a home fuel what is left and profitable for the recipe, of tallow for soap's named input its allowance above reserve,
/// of any other fuel nothing, and of everything else all.
#[must_use]
pub fn within_spare_for(
    rules: &Rules,
    spare: &SpareFuel,
    tallow: Option<&SpareTallow>,
    method: &Method,
    recipe: &Recipe,
    prices: &[u64],
    available: &[u64],
) -> Vec<u64> {
    let goods = available.iter().zip(&rules.goods).enumerate();
    goods
        .map(|(good, (&free, item))| {
            if item.category_supplied("fuel", 1) == 0 {
                return free;
            }
            if let Some(tallow) = tallow
                && usize::try_from(tallow.good).ok() == Some(good)
                && matches!(&recipe.input, RecipeInput::Good(id) if id == &item.id)
            {
                return tallow.left.min(
                    free.saturating_sub(tallow.claimed)
                        .saturating_sub(tallow.reserve),
                );
            }
            if !is_home_fuel(item) || !fuel_margin_allows(rules, prices, method, recipe, good) {
                return 0;
            }
            let held = u32::try_from(good).ok().and_then(|good| spare.get(&good));
            held.map_or(0, |held| held.left.min(free.saturating_sub(held.claimed)))
        })
        .collect()
}

/// Take `milli` of a good out of the account: the method's own use from what is left for it, any other use from its claim first.
pub fn spend(spare: &mut SpareFuel, good: usize, milli: u64, own: bool) {
    let held = u32::try_from(good)
        .ok()
        .and_then(|good| spare.get_mut(&good));
    if let Some(held) = held {
        let from_claim = if own { 0 } else { milli.min(held.claimed) };
        held.claimed -= from_claim;
        held.left = held.left.saturating_sub(milli - from_claim);
    }
}

/// Take `milli` of tallow out of the soap tallow allowance, crediting non-spare claims first.
pub fn spend_tallow(tallow: Option<&mut SpareTallow>, good: usize, milli: u64, own: bool) {
    let Some(tallow) = tallow else { return };
    if usize::try_from(tallow.good).ok() != Some(good) {
        return;
    }
    let from_claim = if own { 0 } else { milli.min(tallow.claimed) };
    tallow.claimed -= from_claim;
    tallow.left = tallow.left.saturating_sub(milli - from_claim);
}

/// Reckon in a look ahead what one piece of work pays for a fuel by use, in thousandths.
///
/// # Errors
/// Returns an error if the account overflows or more is taken than opened.
pub fn reckon(
    spare: &mut SpareFuel,
    good: usize,
    taken: Taken,
    own: bool,
) -> Result<u64, DataError> {
    let held = u32::try_from(good)
        .ok()
        .and_then(|good| spare.get_mut(&good));
    held.map_or(Some(0), |held| held.look.take(taken, own))
        .ok_or_else(|| missing_data("fuel.after_homes".into(), "invalid fuel account"))
}

/// Store the spare fuel that the workshops weighed on `building`'s recipe state.
pub fn set_weighed(building: &mut BuildingState, spare: Option<MorningSpare>) {
    if let Some(spare) = spare {
        building.recipe_state.spare_fuel = Some(spare.fuels);
        building.recipe_state.spare_tallow = spare.tallow;
    } else {
        building.recipe_state.spare_fuel = None;
        building.recipe_state.spare_tallow = None;
    }
}

/// What `building` holds of each fuel of an account, in thousandths of whole and opened stock.
#[must_use]
pub fn held(
    rules: &Rules,
    building: &BuildingState,
    spare: Option<&SpareFuel>,
) -> BTreeMap<usize, u64> {
    let goods = spare.into_iter().flat_map(BTreeMap::keys);
    goods
        .filter_map(|&good| {
            let good = usize::try_from(good).ok()?;
            let id = &rules.goods.get(good)?.id;
            let opened = building.recipe_state.pantry_milli.get(id).copied();
            let whole = building.stock.get(good)?.checked_mul(1000)?;
            Some((good, whole.checked_add(opened.unwrap_or(0))?))
        })
        .collect()
}

/// The heat of the fuel in `stock` and in the hearth, in thousandths of a fuel unit.
///
/// # Errors
/// Returns an error when the stock does not fit the goods or the sum overflows.
pub fn fuel_holding(rules: &Rules, stock: &[u64], hearth: u64) -> Result<u128, DataError> {
    if stock.len() != rules.goods.len() {
        return Err(missing_data(
            "fuel.stock".to_owned(),
            "stock dimensions do not match goods",
        ));
    }
    let mut total = u128::from(hearth);
    rules.for_each_fuel_member(|index, supply| {
        let amount = stock[index];
        if amount != 0 {
            total = total
                .checked_add(u128::from(amount).saturating_mul(supply))
                .ok_or_else(|| missing_data("fuel.holding".to_owned(), "holding overflow"))?;
        }
        Ok(())
    })?;
    Ok(total)
}

/// `moved` of a home's saved claims at a building have left it. The worth it had drawn goes with them as they stand to its whole claim,
/// what is saved and what its days have earned, rounded down: the home that stays keeps the odd worth.
pub(crate) fn claims_moved(
    building: &mut BuildingState,
    worked: &JobDays,
    index: usize,
    (source, destination): (u32, Option<u32>),
    moved: u64,
) -> Option<()> {
    let part = &building.workers_part;
    let Some(&drawn) = part.drawn.get(&source).filter(|_| moved > 0) else {
        return Some(());
    };
    let pop = usize::try_from(source).ok()?;
    let days = part.month_days.into();
    let earned = worked_pay(worked, &building.wage_offers, index, pop, days)?;
    let whole = [&building.wage_arrears, &building.wage_current]
        .iter()
        .filter_map(|claims| claims.get(&source))
        .try_fold(moved.checked_add(earned)?, |sum, &left| {
            sum.checked_add(left)
        })?;
    let share = u128::from(drawn).checked_mul(moved.into())? / u128::from(whole);
    let share = u64::try_from(share).ok()?;
    let part = &mut building.workers_part;
    part.move_worth(source, destination, share, moved)?;
    Some(())
}

/// Reconcile surviving locked units after a loss has exhausted unlocked stock.
/// Returns the locked month-make units lost; an error leaves all holds unchanged.
///
/// # Errors
/// Refuses an invalid saved order, hold split or survivor count.
pub(crate) fn reconcile_good_locks(
    contracts: &mut ContractBook,
    place: &str,
    building: u32,
    good: u32,
    survivors: u64,
) -> Result<u64, &'static str> {
    let unique: std::collections::BTreeSet<_> = contracts.estate_order.iter().copied().collect();
    if unique.len() != contracts.estate_order.len() || unique.len() != contracts.estates.len() {
        return Err("estate order invalid");
    }
    let resource = Resource::Good(good);
    let mut ids = Vec::new();
    let mut splits = Vec::new();
    for &id in &contracts.estate_order {
        let hold = contracts.estates.get(&id).ok_or("estate order invalid")?;
        if hold.place != place {
            continue;
        }
        let total = hold
            .buildings
            .get(&building)
            .and_then(|items| items.get(&resource))
            .copied()
            .unwrap_or(0);
        if total == 0 {
            continue;
        }
        let made = hold
            .building_made
            .get(&building)
            .and_then(|goods| goods.get(&good))
            .copied()
            .unwrap_or(0);
        ids.push(id);
        splits.push(HoldSplit {
            old: total.checked_sub(made).ok_or("estate make lock invalid")?,
            made,
        });
    }
    let before = splits
        .iter()
        .try_fold(0_u64, |sum, split| sum.checked_add(split.made))
        .ok_or("estate make lock overflow")?;
    retain_locked(&mut splits, survivors).ok_or("estate survivor allocation invalid")?;
    let after = splits
        .iter()
        .try_fold(0_u64, |sum, split| sum.checked_add(split.made))
        .ok_or("estate make lock overflow")?;
    for (id, split) in ids.into_iter().zip(splits) {
        let hold = contracts
            .estates
            .get_mut(&id)
            .ok_or("estate order invalid")?;
        let lock = hold
            .buildings
            .get_mut(&building)
            .and_then(|goods| goods.get_mut(&resource))
            .ok_or("estate lock missing")?;
        *lock = split
            .old
            .checked_add(split.made)
            .ok_or("estate lock overflow")?;
        if split.made == 0 {
            if let Some(goods) = hold.building_made.get_mut(&building) {
                goods.remove(&good);
                if goods.is_empty() {
                    hold.building_made.remove(&building);
                }
            }
        } else {
            hold.building_made
                .entry(building)
                .or_default()
                .insert(good, split.made);
        }
    }
    before
        .checked_sub(after)
        .ok_or("estate make allocation invalid")
}

/// Bring the animals held in a building into line with a month's births and deaths of its herd, and give how many are still held.
///
/// # Errors
/// Returns an error if the held animals do not fit the herd.
pub fn reconcile_herd_step(
    contracts: &mut ContractBook,
    place: &str,
    building: u32,
    species: u32,
    starting: u64,
    step: &crate::herd::ResultStep,
) -> Result<u64, &'static str> {
    let after_natural = starting
        .checked_sub(step.natural_deaths)
        .ok_or("natural death overflow")?;
    if after_natural
        .checked_add(step.births)
        .and_then(|heads| heads.checked_sub(step.cap_deaths))
        != Some(step.heads)
    {
        return Err("herd step inconsistent");
    }
    if contracts.estates.is_empty() && contracts.estate_order.is_empty() {
        return Ok(0);
    }
    let mut next = contracts.clone();
    next.reconcile_herd_locks(place, building, species, after_natural)?;
    let held = next.reconcile_herd_locks(place, building, species, step.heads)?;
    *contracts = next;
    Ok(held)
}

/// Adds a day's staffed days to its boat's balance in whole millionths, rounded down. Exact, a balance that is never cleared would gather the
/// fractions of every day of repair for years, until no save could hold it.
/// A level without a boat keeps none, nor does one whose boat goes no metres, or whose land the caller never gave.
#[inline]
pub fn add_boat_day(record: &mut LevelRecord, staffed: &ExactRatio) {
    if record.boat.is_none() || record.boat_wear.way.is_none_or(|way| way.under_way == 0) {
        return;
    }
    let micro = (staffed * ExactRatio::from(MICRO)).floor();
    record.boat_wear.days += micro / ExactRatio::from(MICRO);
}

/// The parts of a staffed day that a balance counts.
pub const MICRO: u64 = 1_000_000;

/// The fuel that a home burns against the cold in `days` days with this many degree-hours.
///
/// # Errors
/// Returns an error for an unknown kind of pop or an overflow.
pub fn fuel_year_need(
    rules: &Rules,
    pop: &PopState,
    days: u64,
    degree_hours: u64,
) -> Result<u128, DataError> {
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(|| missing_data(format!("pop_types.{}", pop.kind), "definition is missing"))?;
    let overflow = || missing_data("fuel.year".to_owned(), "year target overflow");
    let flat = u128::from(kind.fuel_need_milli_day)
        .checked_mul(u128::from(days))
        .ok_or_else(overflow)?;
    let heat = u128::from(kind.fuel_heat_micro_per_degree_day)
        .checked_mul(u128::from(degree_hours))
        .ok_or_else(overflow)?
        / 240_000;
    let people = u128::from(pop.workers) + u128::from(pop.dependents);
    people
        .checked_mul(flat.checked_add(heat).ok_or_else(overflow)?)
        .ok_or_else(overflow)
}

/// The fuel that a home burns in a year against the cold, by the weather of the place's last twelve months.
///
/// # Errors
/// Returns an error when the months are not twelve or the sum overflows.
pub fn fuel_year_target(
    rules: &Rules,
    place: &PlaceState,
    pop: &PopState,
) -> Result<u128, DataError> {
    let overflow = || missing_data(format!("places.{}.fuel", place.id), "year record overflow");
    if place.dh_months.len() != 12 || place.dh_month_days.len() != 12 {
        return Err(missing_data(
            format!("places.{}.fuel", place.id),
            "expected twelve months",
        ));
    }
    let degree_hours = place
        .dh_months
        .iter()
        .try_fold(0_u64, |sum, value| sum.checked_add(*value))
        .ok_or_else(overflow)?;
    let days = place
        .dh_month_days
        .iter()
        .map(|days| u64::from(*days))
        .sum();
    fuel_year_need(rules, pop, days, degree_hours)
}

/// Zero reserve for each building: survival fuel is held in personal stores.
pub fn no_building_fuel_reserves(
    rules: &Rules,
    place: &PlaceState,
    _prices: &[u64],
) -> Vec<Vec<u64>> {
    vec![vec![0; rules.goods.len()]; place.buildings.len()]
}

pub(crate) type OwnershipAndAllowances = (Vec<Vec<u64>>, Vec<Vec<u64>>);

/// The owner shares of every building, and what each home may take of the common storehouse today.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
///
/// # Panics
/// It does not in practice: the building was chosen for its accounts.
pub fn daily_ownership(
    place: &mut PlaceState,
    goods: usize,
) -> Result<OwnershipAndAllowances, DataError> {
    let mut owners = Vec::with_capacity(place.buildings.len());
    for index in 0..place.buildings.len() {
        owners.push(resolve_owner_shares(place, index)?);
    }
    let mut allowances = vec![vec![0; goods]; place.pops.len()];
    if let Some(index) = place
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some())
    {
        let account = &place.buildings[index]
            .storehouse_accounts
            .as_ref()
            .expect("selected account")
            .communal;
        if account.len() != goods {
            return Err(missing_data(
                "storehouse.accounts".to_owned(),
                "communal account dimensions do not match goods",
            ));
        }
        if owners[index].iter().any(|share| *share > 0) {
            for (good, amount) in account.iter().enumerate() {
                let awards = largest_remainder(*amount, &owners[index])
                    .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
                for (pop, award) in awards.into_iter().enumerate() {
                    allowances[pop][good] = award;
                }
            }
        }
    }
    Ok((owners, allowances))
}

pub(crate) fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

// Floor only after adding all pool shares. Big integers are an overflow fallback,
// not rational objects or a per-day saved fraction.
pub(crate) fn floor_fraction_sum(parts: &[(u128, u128)]) -> Option<u64> {
    let mut numerator = 0_u128;
    let mut denominator = 1_u128;
    let mut wide = false;
    for &(part, divisor) in parts {
        if divisor == 0 {
            return None;
        }
        let common = gcd(denominator, divisor);
        let left = divisor / common;
        let right = denominator / common;
        let next = numerator
            .checked_mul(left)
            .and_then(|a| part.checked_mul(right).and_then(|b| a.checked_add(b)))
            .zip(denominator.checked_mul(left));
        let Some((n, d)) = next else {
            wide = true;
            break;
        };
        let reduced = gcd(n, d);
        numerator = n / reduced;
        denominator = d / reduced;
    }
    if !wide {
        return u64::try_from(numerator / denominator).ok();
    }
    let mut numerator = num_bigint::BigUint::from(0_u8);
    let mut denominator = num_bigint::BigUint::from(1_u8);
    for &(part, divisor) in parts {
        if divisor == 0 {
            return None;
        }
        numerator = numerator * divisor + num_bigint::BigUint::from(part) * &denominator;
        denominator *= divisor;
    }
    u64::try_from(numerator / denominator).ok()
}

/// Attribute pooled effective days to levels by each level's places in every job.
/// Each level's sum is floored once to a whole millionth-day.
///
/// # Errors
/// Returns an error when levels, pools, saved staffing or totals do not agree.
pub fn level_staffed_micro(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("production.attendance".into(), "invalid level attribution");
    if pools.len() != staffed.len() {
        return Err(fail());
    }
    for (pool, &days) in pools.iter().zip(staffed) {
        if days > pool.places.checked_mul(1_000_000).ok_or_else(fail)? {
            return Err(fail());
        }
    }
    let mut totals = vec![0_u64; pools.len()];
    let mut result = Vec::with_capacity(building.level_records.len());
    for record in &building.level_records {
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(fail)?;
        let mut parts = Vec::new();
        if !record.paused {
            for job in &method.jobs {
                let index = pools
                    .iter()
                    .position(|pool| pool.job.id == job.id)
                    .ok_or_else(fail)?;
                let places = record.places_of(job.places);
                totals[index] = totals[index].checked_add(places).ok_or_else(fail)?;
                let pool = pools[index].places;
                if pool != 0 {
                    parts.push((
                        u128::from(staffed[index]) * u128::from(places),
                        u128::from(pool),
                    ));
                } else if places != 0 || staffed[index] != 0 {
                    return Err(fail());
                }
            }
        }
        result.push(floor_fraction_sum(&parts).ok_or_else(fail)?);
    }
    if totals
        .iter()
        .zip(pools)
        .any(|(total, pool)| *total != pool.places)
    {
        return Err(fail());
    }
    Ok(result)
}

/// Convert authored stock inputs to exact normalized requirements.
///
/// # Errors
/// Returns an error for an invalid good, input type or coefficient.
pub fn requirements(
    rules: &Rules,
    method: &Method,
    recipe: &Recipe,
) -> Result<Vec<Requirement>, DataError> {
    let make_input =
        |input: &RecipeInput, numerator: u64, denominator: u64| -> Result<Requirement, DataError> {
            if numerator == 0 || denominator == 0 {
                return Err(missing_data("recipe.batch".into(), "invalid coefficient"));
            }
            let quantity = ExactRatio::from_signed(i128::from(numerator), i128::from(denominator));
            match input {
                RecipeInput::Good(id) => {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| &good.id == id)
                        .ok_or_else(|| missing_data("recipe.batch".into(), "unknown good"))?;
                    Ok(Requirement {
                        input: Input::Good(good),
                        per_batch: quantity,
                    })
                }
                RecipeInput::Class(id) => Ok(Requirement {
                    input: Input::Class {
                        id: id.clone(),
                        quality: method.input_quality_pm.clone(),
                    },
                    per_batch: quantity / BigInt::from(1000),
                }),
                _ => Err(missing_data("recipe.batch".into(), "non-stock input")),
            }
        };
    let mut requirements = vec![make_input(
        &recipe.input,
        recipe.input_units,
        recipe.input_denominator,
    )?];
    for item in &recipe.extra_inputs {
        requirements.push(make_input(
            &item.input,
            item.quantity.numerator,
            item.quantity.denominator,
        )?);
    }
    Ok(requirements)
}
