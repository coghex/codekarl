//! Ordered annual assignment of building stock to input purposes.

use std::collections::BTreeMap;

use num_bigint::BigInt;
use num_rational::BigRational;

use crate::{DataError, Rules, fuel, missing_data, recipe};

mod group;

/// Runtime identity for one immutable set of rules; never serialized.
#[derive(Debug, Default)]
pub struct RulesIdentity(std::sync::Arc<()>);

impl Clone for RulesIdentity {
    fn clone(&self) -> Self {
        Self::default()
    }
}
impl PartialEq for RulesIdentity {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}
impl Eq for RulesIdentity {}

/// Derived per-place memoization shared by the place's temporary stock views.
/// It is not encoded in saves, and does not participate in state equality.
#[derive(Clone, Debug, Default)]
pub struct Cache(std::sync::Arc<std::sync::Mutex<CacheState>>);

impl PartialEq for Cache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}
impl Eq for Cache {}

#[derive(Debug, Default)]
struct CacheState {
    rules: Option<std::sync::Arc<()>>,
    buildings: Vec<Option<CachedBuilding>>,
    #[cfg(test)]
    disabled: bool,
    #[cfg(test)]
    target_computations: usize,
    #[cfg(test)]
    plan_computations: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TargetsKey {
    kind: String,
    levels: Vec<u32>,
    year: u16,
    prices: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlanKey {
    stock: Vec<u64>,
    pantry: BTreeMap<String, u64>,
    fractions: BTreeMap<String, crate::RecipeFraction>,
}

#[derive(Debug)]
struct CachedBuilding {
    key: TargetsKey,
    targets: Vec<Purpose>,
    groups: Vec<group::Group>,
    recipe_count: usize,
    plan: Option<(PlanKey, StockPlan)>,
}

/// Look up the same planner result for the exact building view at this read.
pub(crate) fn cached_plan(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
    missing_entry: &str,
) -> Result<StockPlan, DataError> {
    let building = &place.buildings[index];
    let key = TargetsKey {
        kind: building.kind.clone(),
        levels: building
            .level_records
            .iter()
            .map(|level| level.method)
            .collect(),
        year: place.supply_year,
        prices: prices.to_vec(),
    };
    let view = PlanKey {
        stock: building.stock.clone(),
        pantry: building.recipe_state.pantry_milli.clone(),
        fractions: building.recipe_state.pantry_fractions.clone(),
    };
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(test)]
    if cache.disabled {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| missing_data(missing_entry.into(), "unknown building"))?;
        let (mut targets, upkeep) =
            annual_targets_parts(rules, definition, building, place.supply_year, prices)?;
        let recipe_count = targets.len();
        targets.extend(upkeep);
        let groups = group::groups(rules, definition, building, place.supply_year, prices)?;
        return grouped_plan(rules, building, prices, &targets, &groups, recipe_count);
    }
    if cache
        .rules
        .as_ref()
        .is_none_or(|previous| !std::sync::Arc::ptr_eq(previous, &rules.supply_rules_identity.0))
    {
        cache.buildings.clear();
        cache.rules = Some(std::sync::Arc::clone(&rules.supply_rules_identity.0));
    }
    if cache.buildings.len() <= index {
        cache.buildings.resize_with(index + 1, || None);
    }
    if cache.buildings[index]
        .as_ref()
        .is_none_or(|entry| entry.key != key)
    {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| missing_data(missing_entry.into(), "unknown building"))?;
        let (mut targets, upkeep) =
            annual_targets_parts(rules, definition, building, place.supply_year, prices)?;
        let recipe_count = targets.len();
        targets.extend(upkeep);
        let groups = group::groups(rules, definition, building, place.supply_year, prices)?;
        cache.buildings[index] = Some(CachedBuilding {
            key,
            targets,
            groups,
            recipe_count,
            plan: None,
        });
        #[cfg(test)]
        {
            cache.target_computations += 1;
        }
    }
    let entry = cache.buildings[index]
        .as_mut()
        .expect("entry installed above");
    if let Some((cached_view, plan)) = &entry.plan
        && *cached_view == view
    {
        return Ok(plan.clone());
    }
    let plan = grouped_plan(
        rules,
        building,
        prices,
        &entry.targets,
        &entry.groups,
        entry.recipe_count,
    )?;
    entry.plan = Some((view, plan.clone()));
    #[cfg(test)]
    {
        cache.plan_computations += 1;
    }
    Ok(plan)
}

/// A purpose targets a direct good or an input class.
#[derive(Clone, Debug)]
pub enum Input {
    /// Physical units of a good.
    Good(usize),
    /// Units of a class, with per-good quality in per-mille.
    Class {
        /// Functional class key.
        id: String,
        /// Quality overrides; omitted goods use 1000.
        quality: BTreeMap<String, u64>,
    },
}

/// An annual target in the input's own units.
#[derive(Clone, Debug)]
pub struct Purpose {
    /// The good or class the purpose consumes.
    pub input: Input,
    /// Target at full staffing.
    pub target: BigRational,
}

/// Whole goods and opened pantry balances assigned to one purpose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// Whole units assigned, indexed by good.
    pub stock: Vec<u64>,
    /// Open pantry balances assigned, indexed by good.
    pub pantry: Vec<BigRational>,
    /// Unfilled target, in the purpose's own units.
    pub shortfall: BigRational,
}

/// Building stock reserved for annual purposes and the remaining whole-unit wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockPlan {
    /// Whole physical stock unavailable for outside draws or sale.
    pub protected: Vec<u64>,
    /// Whole units wanted by good, summed across purposes.
    pub wants: Vec<u64>,
}

/// Assign annual purposes once, then form whole wants.
///
/// # Errors
/// Returns an error for inconsistent dimensions, invalid pantry data or overflow.
pub fn plan_stock(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
) -> Result<StockPlan, DataError> {
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.plan".into(),
            "stock dimensions differ",
        ));
    }
    let mut stock = building.stock.clone();
    let mut pantry = rules
        .goods
        .iter()
        .map(|good| {
            let whole = building
                .recipe_state
                .pantry_milli
                .get(&good.id)
                .copied()
                .unwrap_or(0);
            let fraction =
                recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
            Ok((BigRational::from_integer(whole.into()) + fraction) / BigInt::from(1000))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let assigned = assign(rules, prices, &mut stock, &mut pantry, purposes)?;
    let mut wants = vec![0_u64; rules.goods.len()];
    for (purpose, assignment) in purposes.iter().zip(assigned) {
        if let Some((good, units)) = order(rules, prices, &purpose.input, &assignment.shortfall)? {
            wants[good] = wants[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
        }
    }
    let protected = building
        .stock
        .iter()
        .zip(stock)
        .map(|(&held, free)| held - free)
        .collect();
    Ok(StockPlan { protected, wants })
}

fn grouped_plan(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
    groups: &[group::Group],
    recipe_count: usize,
) -> Result<StockPlan, DataError> {
    if groups.is_empty() {
        return plan_stock(rules, building, prices, purposes);
    }
    if building.stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.plan".into(),
            "stock dimensions differ",
        ));
    }
    let mut stock = building.stock.clone();
    let mut pantry = rules
        .goods
        .iter()
        .map(|good| {
            let whole = building
                .recipe_state
                .pantry_milli
                .get(&good.id)
                .copied()
                .unwrap_or(0);
            let fraction =
                recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
            Ok((BigRational::from_integer(whole.into()) + fraction) / BigInt::from(1000))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let mut wants = vec![0_u64; rules.goods.len()];
    let mut adjustment = BigRational::from_integer(0.into());
    let mut index = 0;
    while index < purposes.len() {
        if let Some(group) = groups.iter().find(|group| group.start == index) {
            let result = group::plan(rules, prices, &mut stock, &mut pantry, group)?;
            for (want, extra) in wants.iter_mut().zip(result.wants) {
                *want = want
                    .checked_add(extra)
                    .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
            }
            adjustment += result.container_delta;
            index = group.end;
            continue;
        }
        let mut purpose = purposes[index].clone();
        if index >= recipe_count
            && matches!(&purpose.input, Input::Class { id, .. } if id == "container")
        {
            purpose.target += &adjustment;
        }
        let assignment = assign(
            rules,
            prices,
            &mut stock,
            &mut pantry,
            std::slice::from_ref(&purpose),
        )?
        .remove(0);
        if let Some((good, units)) = order(rules, prices, &purpose.input, &assignment.shortfall)? {
            wants[good] = wants[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("supply.plan".into(), "want overflow"))?;
        }
        index += 1;
    }
    let protected = building
        .stock
        .iter()
        .zip(stock)
        .map(|(&held, free)| held - free)
        .collect();
    Ok(StockPlan { protected, wants })
}

/// Full-staffing annual input targets, including standing paused levels.
///
/// Recipe inputs are in method and recipe rank order; tools, containers and
/// cordage follow in that order. Targets do not depend on current stock.
///
/// # Errors
/// Returns an error for invalid rules, level records, calendar or prices.
#[expect(
    clippy::too_many_lines,
    reason = "The annual purposes share one ordered walk over the level records."
)]
fn annual_targets_parts(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<(Vec<Purpose>, Vec<Purpose>), DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.targets".into(),
            "price dimensions differ",
        ));
    }
    let mut counts = vec![0_u64; definition.methods.len()];
    for record in &building.level_records {
        let count = counts
            .get_mut(record.method as usize)
            .ok_or_else(|| missing_data("supply.targets".into(), "unknown method"))?;
        *count = count
            .checked_add(1)
            .ok_or_else(|| missing_data("supply.targets".into(), "level overflow"))?;
    }
    let year_days: u64 = (1..=12)
        .map(|month| ck_sim::days_in_month(year, month).map(u64::from))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| missing_data("supply.targets".into(), "invalid year"))?
        .into_iter()
        .sum();
    let zero = BigRational::from_integer(0.into());
    let mut result = Vec::new();
    let mut tools = zero.clone();
    let mut containers = zero.clone();
    let mut cordage = zero.clone();
    for (method, count) in definition.methods.iter().zip(counts) {
        if count == 0 {
            continue;
        }
        let workers = method
            .jobs
            .iter()
            .try_fold(0_u64, |sum, job| sum.checked_add(u64::from(job.places)))
            .ok_or_else(|| missing_data("supply.targets".into(), "workers overflow"))?;
        tools += BigRational::new(BigInt::from(count) * BigInt::from(workers), 10.into());
        tools += BigRational::new(
            BigInt::from(count)
                * BigInt::from(method.gear_annual_milli.get("tools").copied().unwrap_or(0)),
            1000.into(),
        );
        cordage += BigRational::new(
            BigInt::from(count)
                * BigInt::from(
                    method
                        .gear_annual_milli
                        .get("cordage")
                        .copied()
                        .unwrap_or(0),
                ),
            1000.into(),
        );
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let places = method
            .jobs
            .iter()
            .find(|job| job.id == producer)
            .map_or(0, |job| u64::from(job.places));
        let mut recipes = Vec::new();
        for item in &method.recipes {
            if !matches!(
                item.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            ) {
                continue;
            }
            let mut value = BigInt::from(0);
            for (id, amount) in &item.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("supply.targets".into(), "unknown output"))?;
                value += BigInt::from(*amount) * BigInt::from(prices[index]);
            }
            recipes.push((item, value));
        }
        recipes.sort_by(|(a, av), (b, bv)| {
            (bv * BigInt::from(a.work_milli)).cmp(&(av * BigInt::from(b.work_milli)))
        });
        for (item, _) in recipes {
            if item.work_milli == 0 {
                return Err(missing_data("supply.targets".into(), "zero work"));
            }
            let days = if let Some(season) = &item.season {
                let months = rules
                    .seasons
                    .get(season)
                    .ok_or_else(|| missing_data("supply.targets".into(), "unknown season"))?;
                let mut days = 0_u64;
                for month in 1..=12 {
                    if months.get(usize::from(month - 1)).copied().unwrap_or(0) > 0 {
                        days +=
                            u64::from(ck_sim::days_in_month(year, month).map_err(|_| {
                                missing_data("supply.targets".into(), "invalid month")
                            })?);
                    }
                }
                days
            } else {
                year_days
            };
            let batches = BigRational::new(
                BigInt::from(count)
                    * BigInt::from(places)
                    * BigInt::from(days)
                    * BigInt::from(1000),
                BigInt::from(item.work_milli),
            );
            for requirement in crate::recipe_batch::requirements(rules, method, item)? {
                result.push(Purpose {
                    input: requirement.input,
                    target: requirement.per_batch * &batches,
                });
            }
            for (good, output_milli) in &item.outputs_milli {
                if let Some(ratio) = method.containers_per_output.get(good) {
                    containers += &batches
                        * BigRational::new(
                            BigInt::from(*output_milli) * BigInt::from(ratio.numerator),
                            BigInt::from(1000) * BigInt::from(ratio.denominator),
                        );
                }
            }
        }
    }
    let mut upkeep = Vec::new();
    for (class, target) in [
        ("tools", tools),
        ("container", containers),
        ("cordage", cordage),
    ] {
        if target > zero {
            upkeep.push(Purpose {
                input: Input::Class {
                    id: class.into(),
                    quality: BTreeMap::new(),
                },
                target,
            });
        }
    }
    Ok((result, upkeep))
}

/// Full-staffing annual recipe and upkeep targets in allocation order.
///
/// # Errors
/// Returns an error for invalid rules, records, calendar or prices.
pub fn annual_targets(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<Vec<Purpose>, DataError> {
    let (mut recipes, upkeep) = annual_targets_parts(rules, definition, building, year, prices)?;
    recipes.extend(upkeep);
    Ok(recipes)
}

fn opening_member_with_room(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
    capacity: u128,
) -> Result<Option<(usize, u64)>, DataError> {
    for good in fuel::class_ranking(rules, prices, class, quality, false)? {
        let cap = crate::building_good_cap(rules, building, good)?;
        let room = crate::room_by_cap_and_volume(
            rules,
            &building.stock,
            good,
            cap,
            capacity,
            None,
            u64::MAX,
        )?;
        if room > 0 {
            return Ok(Some((good, room)));
        }
    }
    Ok(None)
}

fn opening_choice(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    input: &Input,
    capacity: u128,
) -> Result<Option<usize>, DataError> {
    match input {
        Input::Good(good) => {
            let cap = crate::building_good_cap(rules, building, *good)?;
            let room = crate::room_by_cap_and_volume(
                rules,
                &building.stock,
                *good,
                cap,
                capacity,
                None,
                u64::MAX,
            )?;
            Ok((room > 0).then_some(*good))
        }
        Input::Class { id, quality } => Ok(opening_member_with_room(
            rules, building, prices, id, quality, capacity,
        )?
        .map(|(good, _)| good)),
    }
}

fn grant_grouped_opening(
    rules: &Rules,
    building: &mut crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
    groups: &[group::Group],
    recipe_count: usize,
) -> Result<(), DataError> {
    let capacity = crate::store_capacity_ml(rules, building)?;
    loop {
        let mut stock = building.stock.clone();
        let mut pantry = rules
            .goods
            .iter()
            .map(|good| {
                let whole = building
                    .recipe_state
                    .pantry_milli
                    .get(&good.id)
                    .copied()
                    .unwrap_or(0);
                let fraction =
                    recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
                Ok((BigRational::from_integer(whole.into()) + fraction) / BigInt::from(1000))
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let mut adjustment = BigRational::from_integer(0.into());
        let mut next = None;
        let mut index = 0;
        while index < purposes.len() {
            if let Some(group) = groups.iter().find(|group| group.start == index) {
                let prepass = group::opening_shortfalls(rules, prices, &stock, &pantry, group)?;
                for (input, _) in prepass {
                    if let Some(good) = opening_choice(rules, building, prices, &input, capacity)? {
                        next = Some(good);
                        break;
                    }
                }
                if next.is_some() {
                    break;
                }
                let plan = group::plan(rules, prices, &mut stock, &mut pantry, group)?;
                adjustment += plan.container_delta;
                for (input, _) in plan.shortfalls {
                    if let Some(good) = opening_choice(rules, building, prices, &input, capacity)? {
                        next = Some(good);
                        break;
                    }
                }
                if next.is_some() {
                    break;
                }
                index = group.end;
                continue;
            }
            let mut purpose = purposes[index].clone();
            if index >= recipe_count
                && matches!(&purpose.input, Input::Class { id, .. } if id == "container")
            {
                purpose.target += &adjustment;
            }
            let assignment = assign(
                rules,
                prices,
                &mut stock,
                &mut pantry,
                std::slice::from_ref(&purpose),
            )?
            .remove(0);
            if assignment.shortfall > BigRational::from_integer(0.into()) {
                next = opening_choice(rules, building, prices, &purpose.input, capacity)?;
                if next.is_some() {
                    break;
                }
            }
            index += 1;
        }
        let Some(good) = next else { break };
        building.stock[good] = building.stock[good]
            .checked_add(1)
            .ok_or_else(|| missing_data("supply.opening".into(), "stock overflow"))?;
    }
    Ok(())
}

/// Seed opening upkeep after assigning the shipped stock to its existing purposes.
///
/// # Errors
/// Returns an error for invalid stock, targets, storage limits or arithmetic overflow.
pub fn seed_opening_upkeep(rules: &Rules, place: &mut crate::PlaceState) -> Result<(), DataError> {
    let prices = place.prices_milli.clone();
    for building in &mut place.buildings {
        if building.storehouse_accounts.is_some() || building.level_records.is_empty() {
            continue;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| missing_data("supply.opening".into(), "unknown building"))?;
        let (mut purposes, upkeep) =
            annual_targets_parts(rules, definition, building, place.supply_year, &prices)?;
        let recipe_count = purposes.len();
        purposes.extend(upkeep);
        let groups = group::groups(rules, definition, building, place.supply_year, &prices)?;
        if groups.is_empty() {
            grant_opening_purposes(rules, building, &prices, &purposes)?;
        } else {
            grant_grouped_opening(rules, building, &prices, &purposes, &groups, recipe_count)?;
        }
    }
    Ok(())
}

fn grant_opening_purposes(
    rules: &Rules,
    building: &mut crate::BuildingState,
    prices: &[u64],
    purposes: &[Purpose],
) -> Result<(), DataError> {
    let capacity = crate::store_capacity_ml(rules, building)?;
    loop {
        let mut stock = building.stock.clone();
        let mut pantry = rules
            .goods
            .iter()
            .map(|good| {
                let whole = building
                    .recipe_state
                    .pantry_milli
                    .get(&good.id)
                    .copied()
                    .unwrap_or(0);
                let fraction =
                    recipe::fraction_value(building.recipe_state.pantry_fractions.get(&good.id))?;
                Ok((BigRational::from_integer(whole.into()) + fraction) / BigInt::from(1000))
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let assignments = assign(rules, prices, &mut stock, &mut pantry, purposes)?;
        let mut next = None;
        for (index, (purpose, assignment)) in purposes.iter().zip(assignments).enumerate() {
            if assignment.shortfall <= BigRational::from_integer(0.into()) {
                continue;
            }
            let choice = match &purpose.input {
                Input::Good(good) => {
                    let cap = crate::building_good_cap(rules, building, *good)?;
                    let room = crate::room_by_cap_and_volume(
                        rules,
                        &building.stock,
                        *good,
                        cap,
                        capacity,
                        None,
                        u64::MAX,
                    )?;
                    (room > 0).then_some((*good, room, BigRational::from_integer(1.into())))
                }
                Input::Class { id, quality } => opening_member_with_room(
                    rules, building, prices, id, quality, capacity,
                )?
                .map(|(good, room)| {
                    let contribution = BigRational::new(
                        BigInt::from(rules.goods[good].category_supplied(id, 1))
                            * BigInt::from(
                                quality.get(&rules.goods[good].id).copied().unwrap_or(1000),
                            ),
                        1_000_000.into(),
                    );
                    (good, room, contribution)
                }),
            };
            if let Some((good, room, contribution)) = choice {
                let earlier_can_use =
                    purposes[..index]
                        .iter()
                        .any(|earlier| match &earlier.input {
                            Input::Good(item) => *item == good,
                            Input::Class { id, .. } => {
                                rules.goods[good].category_supplied(id, 1) > 0
                            }
                        });
                // A run can be batched only when no earlier purpose can switch to this good.
                let added = if earlier_can_use {
                    1
                } else {
                    u64::try_from((&assignment.shortfall / contribution).ceil().to_integer())
                        .unwrap_or(u64::MAX)
                        .min(room)
                };
                next = Some((good, added));
                break;
            }
        }
        let Some((good, added)) = next else { break };
        building.stock[good] = building.stock[good]
            .checked_add(added)
            .ok_or_else(|| missing_data("supply.opening".into(), "stock overflow"))?;
    }
    Ok(())
}

/// Sum the annual targets that could be assigned to one good, in whole units.
///
/// # Errors
/// Returns an error if a good index or quantity is invalid.
pub fn target_cap(
    rules: &Rules,
    good_index: usize,
    purposes: &[Purpose],
) -> Result<u64, DataError> {
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("supply.cap".into(), "unknown good"))?;
    let mut cap = 0_u64;
    for purpose in purposes {
        let contribution = match &purpose.input {
            Input::Good(index) if *index == good_index => BigRational::from_integer(1.into()),
            Input::Good(_) => continue,
            Input::Class { id, quality } => {
                let supply = good.category_supplied(id, 1);
                if supply == 0 {
                    continue;
                }
                let quality = quality.get(&good.id).copied().unwrap_or(1000);
                if quality == 0 {
                    return Err(missing_data("supply.cap".into(), "zero quality"));
                }
                BigRational::new(
                    BigInt::from(supply) * BigInt::from(quality),
                    1_000_000.into(),
                )
            }
        };
        let units = u64::try_from((&purpose.target / contribution).ceil().to_integer())
            .map_err(|_| missing_data("supply.cap".into(), "target overflow"))?;
        cap = cap
            .checked_add(units)
            .ok_or_else(|| missing_data("supply.cap".into(), "target overflow"))?;
    }
    Ok(cap)
}

/// Pick the owner with the largest remaining tier-three budget, breaking ties in pop order.
///
/// # Errors
/// Returns an error when owner and budget dimensions differ.
pub fn choose_payer(shares: &[u64], budgets: &[u128]) -> Result<Option<usize>, DataError> {
    if shares.len() != budgets.len() {
        return Err(missing_data(
            "supply.payer".into(),
            "owner and budget dimensions differ",
        ));
    }
    let mut best = None;
    for (index, (&share, &budget)) in shares.iter().zip(budgets).enumerate() {
        if share > 0 && best.is_none_or(|previous| budget > budgets[previous]) {
            best = Some(index);
        }
    }
    Ok(best)
}

/// Draw a class in a forecast, charging each newly opened good once at its own price.
///
/// `stock` is whole unopened units and `pantry` contains physical units already
/// opened. Reuse both across the forecast horizon so pantry contents are sunk.
///
/// # Errors
/// Returns an error for invalid dimensions or quantities, or arithmetic overflow.
pub fn forecast_draw(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [BigRational],
    class: &str,
    quality: &BTreeMap<String, u64>,
    need: &BigRational,
) -> Result<(Vec<BigRational>, u128), DataError> {
    let zero = BigRational::from_integer(0.into());
    if stock.len() != rules.goods.len()
        || pantry.len() != rules.goods.len()
        || pantry.iter().any(|amount| amount < &zero)
    {
        return Err(missing_data(
            "supply.forecast".into(),
            "invalid stock or pantry",
        ));
    }
    let mut available: Vec<_> = stock
        .iter()
        .zip(pantry.iter())
        .map(|(&whole, opened)| {
            let total = opened + BigInt::from(whole);
            BigRational::new((total * BigInt::from(1000)).to_integer(), 1000.into())
        })
        .collect();
    let drawn = recipe::draw_class(rules, prices, &mut available, class, quality, need)?;
    let mut cost = 0_u128;
    for (index, amount) in drawn.iter().enumerate() {
        let debit = BigRational::new(
            (amount * BigInt::from(1000)).ceil().to_integer(),
            1000.into(),
        );
        let from_pantry = pantry[index].clone().min(debit.clone());
        let from_stock = &debit - &from_pantry;
        let opened = u64::try_from(from_stock.ceil().to_integer())
            .map_err(|_| missing_data("supply.forecast".into(), "opening overflow"))?;
        stock[index] = stock[index]
            .checked_sub(opened)
            .ok_or_else(|| missing_data("supply.forecast".into(), "stock underflow"))?;
        pantry[index] += BigRational::from_integer(BigInt::from(opened)) - debit;
        cost = cost
            .checked_add(u128::from(opened) * u128::from(prices[index]))
            .ok_or_else(|| missing_data("supply.forecast".into(), "cost overflow"))?;
    }
    Ok((drawn, cost))
}

/// Choose a purpose's cheapest member and round its shortfall up to whole goods.
///
/// A zero shortfall or a class with no members makes no order. Funding and a
/// building's physical room are applied by the market route.
///
/// # Errors
/// Returns an error for invalid prices, quality, good indices or quantities.
pub fn order(
    rules: &Rules,
    prices: &[u64],
    input: &Input,
    shortfall: &BigRational,
) -> Result<Option<(usize, u64)>, DataError> {
    let zero = BigRational::from_integer(0.into());
    if shortfall < &zero || prices.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.order".into(),
            "invalid prices or shortfall",
        ));
    }
    if shortfall == &zero {
        return Ok(None);
    }
    let (index, effective) = match input {
        Input::Good(index) if *index < rules.goods.len() => {
            (*index, BigRational::from_integer(1.into()))
        }
        Input::Good(_) => return Err(missing_data("supply.order".into(), "unknown good")),
        Input::Class { id, quality } => {
            let Some(index) = fuel::class_ranking(rules, prices, id, quality, false)?
                .first()
                .copied()
            else {
                return Ok(None);
            };
            let good = &rules.goods[index];
            (
                index,
                BigRational::new(
                    BigInt::from(good.category_supplied(id, 1))
                        * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000)),
                    1_000_000.into(),
                ),
            )
        }
    };
    let units = u64::try_from((shortfall / effective).ceil().to_integer())
        .map_err(|_| missing_data("supply.order".into(), "quantity overflow"))?;
    Ok(Some((index, units)))
}

/// Assign stock once, in purpose order, preserving whole units.
///
/// Callers order recipe inputs before upkeep.
/// An opened pantry balance is assigned as one lot; a whole unit assigned above
/// a target remains reserved for that purpose rather than assigned twice.
///
/// # Errors
/// Returns an error for invalid dimensions, quantities, class quality or good index.
pub fn assign(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [BigRational],
    purposes: &[Purpose],
) -> Result<Vec<Assignment>, DataError> {
    let zero = BigRational::from_integer(0.into());
    if stock.len() != rules.goods.len()
        || prices.len() != rules.goods.len()
        || pantry.len() != rules.goods.len()
        || pantry.iter().any(|n| n < &zero)
        || purposes.iter().any(|purpose| purpose.target < zero)
    {
        return Err(missing_data(
            "supply.assignment".into(),
            "invalid dimensions or quantity",
        ));
    }
    let mut assignments = Vec::with_capacity(purposes.len());
    for purpose in purposes {
        let (members, class, quality) = match &purpose.input {
            Input::Good(index) if *index < rules.goods.len() => {
                (vec![*index], None, BTreeMap::new())
            }
            Input::Good(_) => return Err(missing_data("supply.assignment".into(), "unknown good")),
            Input::Class { id, quality } => (
                fuel::class_ranking(rules, prices, id, quality, false)?,
                Some(id.as_str()),
                quality.clone(),
            ),
        };
        let mut result = Assignment {
            stock: vec![0; stock.len()],
            pantry: vec![zero.clone(); stock.len()],
            shortfall: purpose.target.clone(),
        };
        for index in members {
            if result.shortfall == zero {
                break;
            }
            let good = &rules.goods[index];
            let contribution = match class {
                Some(id) => BigRational::new(
                    BigInt::from(good.category_supplied(id, 1))
                        * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000)),
                    1_000_000.into(),
                ),
                None => BigRational::from_integer(1.into()),
            };
            let opened = std::mem::replace(&mut pantry[index], zero.clone());
            result.shortfall = (result.shortfall - &opened * &contribution).max(zero.clone());
            result.pantry[index] = opened;
            if result.shortfall == zero {
                continue;
            }
            let wanted = (&result.shortfall / &contribution).ceil().to_integer();
            let take = u64::try_from(wanted).unwrap_or(u64::MAX).min(stock[index]);
            stock[index] -= take;
            result.stock[index] = take;
            result.shortfall =
                (result.shortfall - contribution * BigInt::from(take)).max(zero.clone());
        }
        assignments.push(result);
    }
    Ok(assignments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ck_sim::Canonical;
    use std::path::Path;

    fn q(n: i64, d: i64) -> BigRational {
        BigRational::new(n.into(), d.into())
    }
    fn class(id: &str, target: BigRational) -> Purpose {
        Purpose {
            input: Input::Class {
                id: id.into(),
                quality: BTreeMap::new(),
            },
            target,
        }
    }
    fn rules() -> Rules {
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap()
    }

    fn cold_plan(
        rules: &Rules,
        place: &crate::PlaceState,
        index: usize,
        prices: &[u64],
    ) -> StockPlan {
        let building = &place.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        let targets =
            annual_targets(rules, definition, building, place.supply_year, prices).unwrap();
        plan_stock(rules, building, prices, &targets).unwrap()
    }

    fn cheese_plan_fixture() -> (Rules, crate::PlaceState, usize, Vec<u64>) {
        use crate::swap_tests::{add_building, good};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        place.supply_year = 769;
        let farm = add_building(&rules, &mut place, "farm", 1);
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let cheese = def
            .methods
            .iter()
            .position(|method| method.id == "cheese_making")
            .unwrap();
        place.buildings[farm].method_levels[cheese] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(cheese).unwrap(),
                None,
                13,
            ));
        let mut prices = place.prices_milli.clone();
        prices[good(&rules, "cow_milk")] = 1;
        prices[good(&rules, "sheep_milk")] = 2;
        prices[good(&rules, "sea_salt")] = 1;
        (rules, place, farm, prices)
    }

    #[test]
    fn alternatives_share_one_year_through_the_cached_plan() {
        use crate::swap_tests::good;
        let (rules, mut place, farm, prices) = cheese_plan_fixture();
        let cow = good(&rules, "cow_milk");
        let sheep = good(&rules, "sheep_milk");
        let salt = good(&rules, "sea_salt");
        let plan = |place: &crate::PlaceState| {
            cached_plan(&rules, place, farm, &prices, "fixture").unwrap()
        };
        let empty = plan(&place);
        assert_eq!(
            (empty.wants[cow], empty.wants[sheep], empty.wants[salt]),
            (3650, 0, 115)
        );
        place.buildings[farm].stock[sheep] = 1825;
        place.buildings[farm].stock[salt] = 58;
        let half = plan(&place);
        assert_eq!(
            (half.wants[cow], half.wants[sheep], half.wants[salt]),
            (1825, 0, 57)
        );
        assert_eq!((half.protected[sheep], half.protected[salt]), (1825, 58));
        place.buildings[farm].stock[sheep] = 1;
        place.buildings[farm].stock[salt] = 1;
        let pound = plan(&place);
        assert_eq!(
            (pound.wants[cow], pound.wants[sheep], pound.wants[salt]),
            (3649, 0, 114)
        );
        assert_eq!(pound.protected[salt], 1);
        place.buildings[farm].stock[sheep] = 1825;
        place.buildings[farm].stock[salt] = 0;
        let no_salt = plan(&place);
        assert_eq!(
            (
                no_salt.wants[cow],
                no_salt.wants[sheep],
                no_salt.wants[salt]
            ),
            (3650, 0, 115)
        );
        assert_eq!(no_salt.protected[sheep], 0);
    }

    #[test]
    fn containers_follow_the_actual_shared_recipe_year() {
        use crate::swap_tests::good;
        let (rules, place, farm, prices) = cheese_plan_fixture();
        let building = &place.buildings[farm];
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let groups = group::groups(&rules, def, building, place.supply_year, &prices).unwrap();
        for (milk, salt) in [(0, 0), (1825, 58), (1, 1)] {
            let mut stock = building.stock.clone();
            stock[good(&rules, "sheep_milk")] = milk;
            stock[good(&rules, "sea_salt")] = salt;
            let mut pantry = vec![q(0, 1); rules.goods.len()];
            let plan = group::plan(&rules, &prices, &mut stock, &mut pantry, &groups[0]).unwrap();
            assert_eq!(&groups[0].full_containers + plan.container_delta, q(73, 40));
        }
    }

    #[test]
    fn alternative_recipes_share_opened_and_unopened_fractions() {
        use crate::swap_tests::good;
        let (rules, place, farm, prices) = cheese_plan_fixture();
        let building = &place.buildings[farm];
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let groups = group::groups(&rules, def, building, place.supply_year, &prices).unwrap();
        let sheep = good(&rules, "sheep_milk");
        let salt = good(&rules, "sea_salt");
        let mut stock = building.stock.clone();
        stock[sheep] = 1;
        stock[salt] = 1;
        let mut pantry = vec![q(0, 1); rules.goods.len()];
        pantry[salt] = q(1, 2);
        let plan = group::plan(&rules, &prices, &mut stock, &mut pantry, &groups[0]).unwrap();
        assert_eq!(plan.wants[salt], 113);
        assert_eq!(stock[salt], 0);
        assert_eq!(pantry[salt], q(0, 1));
    }

    #[test]
    fn opening_completes_held_alternatives_before_granting_the_preferred_input() {
        use crate::swap_tests::good;
        let (mut rules, place, farm, prices) = cheese_plan_fixture();
        for good in &mut rules.goods {
            good.volume_ml = 1;
        }
        let cow = good(&rules, "cow_milk");
        let sheep = good(&rules, "sheep_milk");
        let salt = good(&rules, "sea_salt");
        for (held_sheep, held_salt, want_cow, want_salt) in
            [(0, 0, 3650, 115), (1825, 0, 1825, 115), (0, 115, 3650, 115)]
        {
            let mut current = place.clone();
            current.prices_milli.clone_from(&prices);
            current.buildings[farm].stock[sheep] = held_sheep;
            current.buildings[farm].stock[salt] = held_salt;
            seed_opening_upkeep(&rules, &mut current).unwrap();
            assert_eq!(current.buildings[farm].stock[cow], want_cow);
            assert_eq!(current.buildings[farm].stock[sheep], held_sheep);
            assert_eq!(current.buildings[farm].stock[salt], want_salt);
            let orders = cached_plan(&rules, &current, farm, &prices, "opening").unwrap();
            assert_eq!(
                (orders.wants[cow], orders.wants[sheep], orders.wants[salt]),
                (0, 0, 0)
            );
        }
    }

    #[test]
    fn recipe_preference_and_cache_follow_price_and_stock_views() {
        use crate::swap_tests::good;
        let (rules, mut place, farm, mut prices) = cheese_plan_fixture();
        let cow = good(&rules, "cow_milk");
        let sheep = good(&rules, "sheep_milk");
        let salt = good(&rules, "sea_salt");
        let cached = |place: &crate::PlaceState, prices: &[u64]| {
            cached_plan(&rules, place, farm, prices, "fixture").unwrap()
        };
        let check_cold = |view: &crate::PlaceState, input_prices: &[u64], expected: &StockPlan| {
            view.supply_cache.0.lock().unwrap().disabled = true;
            assert_eq!(&cached(view, input_prices), expected);
            view.supply_cache.0.lock().unwrap().disabled = false;
        };
        let empty = cached(&place, &prices);
        check_cold(&place, &prices, &empty);
        assert_eq!(empty.wants[cow], 3650);
        place.buildings[farm].stock[sheep] = 1825;
        place.buildings[farm].stock[salt] = 58;
        let half = cached(&place, &prices);
        check_cold(&place, &prices, &half);
        assert_eq!(half.wants[cow], 1825);
        let mut book = crate::contracts::ContractBook::default();
        let mut hold = crate::contracts::EstateHold {
            pop: place.pops[0].id,
            place: place.id.clone(),
            ..Default::default()
        };
        hold.buildings.insert(
            u32::try_from(farm).unwrap(),
            BTreeMap::from([
                (
                    crate::contracts::Resource::Good(u32::try_from(sheep).unwrap()),
                    1825,
                ),
                (
                    crate::contracts::Resource::Good(u32::try_from(salt).unwrap()),
                    58,
                ),
            ]),
        );
        book.estates.insert(42, hold);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let masked = locks.supply_view(&place).unwrap();
        assert_eq!(cached(&masked, &prices), empty);
        check_cold(&masked, &prices, &empty);
        assert_eq!(cached(&place, &prices), half);
        check_cold(&place, &prices, &half);
        prices[cow] = 2;
        prices[sheep] = 1;
        let sheep_preferred = cached(&masked, &prices);
        check_cold(&masked, &prices, &sheep_preferred);
        assert_eq!(
            (sheep_preferred.wants[cow], sheep_preferred.wants[sheep]),
            (0, 3650)
        );
        let cow_cheese = good(&rules, "cow_cheese");
        let sheep_cheese = good(&rules, "sheep_cheese");
        prices[cow] = 1;
        prices[sheep] = 1;
        prices[cow_cheese] = 10;
        prices[sheep_cheese] = 10;
        let tie = cached(&masked, &prices);
        assert_eq!((tie.wants[cow], tie.wants[sheep]), (3650, 0));
        check_cold(&masked, &prices, &tie);
    }

    #[test]
    fn single_recipe_methods_keep_the_accepted_targets_and_plans() {
        use crate::swap_tests::add_building;
        let rules = rules();
        let methods: Vec<_> = rules
            .buildings
            .iter()
            .flat_map(|def| {
                def.methods
                    .iter()
                    .filter(|method| method.recipes.len() == 1 && method.producer.is_some())
                    .map(move |method| (def.id.as_str(), method.id.as_str()))
            })
            .collect();
        assert!(methods.len() >= 5);
        for (kind, method_id) in methods {
            let mut place = crate::swap_tests::place(&rules, 1);
            let index = add_building(&rules, &mut place, kind, 1);
            let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
            let method = def.methods.iter().position(|m| m.id == method_id).unwrap();
            place.buildings[index].method_levels[method] = 1;
            place.buildings[index]
                .level_records
                .push(crate::tests::level(
                    0,
                    u32::try_from(method).unwrap(),
                    None,
                    13,
                ));
            let prices = &place.prices_milli;
            let targets = annual_targets(
                &rules,
                def,
                &place.buildings[index],
                place.supply_year,
                prices,
            )
            .unwrap();
            assert!(
                group::groups(
                    &rules,
                    def,
                    &place.buildings[index],
                    place.supply_year,
                    prices
                )
                .unwrap()
                .is_empty()
            );
            assert_eq!(
                cached_plan(&rules, &place, index, prices, "test").unwrap(),
                plan_stock(&rules, &place.buildings[index], prices, &targets).unwrap(),
                "{kind}/{method_id}"
            );
        }
    }

    #[test]
    fn cheese_caps_stay_full_year_and_other_methods_keep_their_own_year() {
        use crate::swap_tests::good;
        let (rules, mut place, farm, prices) = cheese_plan_fixture();
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let targets = annual_targets(
            &rules,
            def,
            &place.buildings[farm],
            place.supply_year,
            &prices,
        )
        .unwrap();
        for (id, expected) in [("cow_milk", 3650), ("sheep_milk", 3650), ("sea_salt", 230)] {
            assert_eq!(
                target_cap(&rules, good(&rules, id), &targets).unwrap(),
                expected,
                "{id}"
            );
        }
        let cheese = cached_plan(&rules, &place, farm, &prices, "test").unwrap();
        let butter = def
            .methods
            .iter()
            .position(|m| m.id == "butter_making")
            .unwrap();
        place.buildings[farm].method_levels[butter] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                1,
                u32::try_from(butter).unwrap(),
                None,
                13,
            ));
        let combined = cached_plan(&rules, &place, farm, &prices, "test").unwrap();
        let cheese_method = def
            .methods
            .iter()
            .position(|m| m.id == "cheese_making")
            .unwrap();
        place.buildings[farm].method_levels[cheese_method] = 0;
        place.buildings[farm]
            .level_records
            .retain(|level| level.method != u32::try_from(cheese_method).unwrap());
        let butter_only = cached_plan(&rules, &place, farm, &prices, "test").unwrap();
        for id in ["cow_milk", "sheep_milk", "sea_salt"] {
            let index = good(&rules, id);
            assert_eq!(
                combined.wants[index],
                cheese.wants[index] + butter_only.wants[index],
                "{id}"
            );
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The witness follows the same five buildings through every cache invalidation boundary."
    )]
    fn cached_plans_match_cold_plans_and_only_recompute_changed_buildings() {
        use crate::swap_tests::{add_building, good};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 3);
        for kind in ["farm", "farm", "farm", "monastery", "demesne"] {
            let index = add_building(&rules, &mut place, kind, 1);
            place.buildings[index]
                .level_records
                .push(crate::tests::level(0, 0, None, 13));
            place.buildings[index].method_levels[0] = 1;
        }
        let butter = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        place.buildings[2].level_records[0].method = u32::try_from(butter).unwrap();
        place.buildings[2].method_levels[0] = 0;
        place.buildings[2].method_levels[butter] = 1;
        let wood = good(&rules, "hardwood");
        let mut prices = place.prices_milli.clone();
        let compare = |place: &crate::PlaceState, prices: &[u64]| {
            for index in 0..5 {
                assert_eq!(
                    cached_plan(&rules, place, index, prices, "supply.protection").unwrap(),
                    cold_plan(&rules, place, index, prices)
                );
            }
        };
        for _ in 0..3 {
            compare(&place, &prices);
        }
        {
            let cache = place.supply_cache.0.lock().unwrap();
            assert_eq!((cache.target_computations, cache.plan_computations), (5, 5));
        }
        place.buildings[1].stock[wood] += 1;
        compare(&place, &prices);
        {
            let cache = place.supply_cache.0.lock().unwrap();
            assert_eq!((cache.target_computations, cache.plan_computations), (5, 6));
        }
        // An estate hold changes the planner view without moving physical stock.
        let mut book = crate::contracts::ContractBook::default();
        let mut hold = crate::contracts::EstateHold {
            pop: place.pops[0].id,
            place: place.id.clone(),
            ..Default::default()
        };
        hold.buildings.insert(
            1,
            BTreeMap::from([(
                crate::contracts::Resource::Good(u32::try_from(wood).unwrap()),
                1,
            )]),
        );
        book.estates.insert(42, hold);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let masked = locks.supply_view(&place).unwrap();
        compare(&masked, &prices);
        compare(&masked, &prices);
        {
            let cache = place.supply_cache.0.lock().unwrap();
            assert_eq!((cache.target_computations, cache.plan_computations), (5, 7));
        }
        compare(&place, &prices); // release the hold, then deliver to another building
        place.buildings[2].stock[wood] += 1;
        compare(&place, &prices);
        place.buildings[3]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 500);
        compare(&place, &prices);
        place.buildings[3].recipe_state.pantry_fractions.insert(
            "hardwood".into(),
            crate::RecipeFraction {
                numerator: vec![1],
                denominator: vec![2],
            },
        );
        compare(&place, &prices);
        prices[wood] += 1;
        compare(&place, &prices);
        place.buildings[4]
            .level_records
            .push(crate::tests::level(1, 0, None, 13));
        compare(&place, &prices);
        place.supply_year += 1;
        compare(&place, &prices);
        // Saving and loading drops the derived cache while preserving the planner view.
        let state = crate::EconomyState {
            places: vec![place.clone()],
            ..Default::default()
        };
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let loaded = crate::EconomyState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        let reloaded = &loaded.places[0];
        assert_eq!(reloaded.supply_cache.0.lock().unwrap().plan_computations, 0);
        compare(reloaded, &prices);
        assert_eq!(reloaded.supply_cache.0.lock().unwrap().plan_computations, 5);
    }

    #[test]
    fn changing_rules_instances_discards_cached_targets_and_plans() {
        use crate::swap_tests::add_building;
        let first = rules();
        let mut place = crate::swap_tests::place(&first, 1);
        let farm = add_building(&first, &mut place, "farm", 1);
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(0, 0, None, 13));
        place.buildings[farm].method_levels[0] = 1;
        let prices = place.prices_milli.clone();
        let plan = cached_plan(&first, &place, farm, &prices, "supply.protection").unwrap();
        assert_eq!(plan, cold_plan(&first, &place, farm, &prices));
        let second = first.clone();
        assert!(!std::sync::Arc::ptr_eq(
            &first.supply_rules_identity.0,
            &second.supply_rules_identity.0
        ));
        let plan = cached_plan(&second, &place, farm, &prices, "supply.protection").unwrap();
        assert_eq!(plan, cold_plan(&second, &place, farm, &prices));
        let stats = place.supply_cache.0.lock().unwrap();
        assert_eq!((stats.target_computations, stats.plan_computations), (2, 2));
    }

    #[test]
    fn changed_class_prices_choose_a_different_member_in_cached_wants() {
        use crate::swap_tests::{add_building, good};
        let mut rules = rules();
        let wood = good(&rules, "hardwood");
        let hemp = good(&rules, "hemp");
        rules.goods[hemp].supplies.insert("tools".into(), 1000);
        rules.goods[hemp].tags.push("tools".into());
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(0, 0, None, 13));
        place.buildings[farm].method_levels[0] = 1;
        let mut prices = place.prices_milli.clone();
        prices[wood] = 1;
        prices[hemp] = 10_000;
        let first = cached_plan(&rules, &place, farm, &prices, "supply.protection").unwrap();
        assert_eq!(first, cold_plan(&rules, &place, farm, &prices));
        assert!(first.wants[wood] > 0);
        prices[wood] = 10_000;
        prices[hemp] = 1;
        let second = cached_plan(&rules, &place, farm, &prices, "supply.protection").unwrap();
        assert_eq!(second, cold_plan(&rules, &place, farm, &prices));
        assert!(second.wants[hemp] > 0);
        assert_ne!(first.wants, second.wants);
    }

    #[test]
    fn cached_owner_draws_match_cold_draws_at_each_existing_refresh() {
        let (rules, mut cached, farm, wood) = survival_draw_fixture();
        cached.buildings[farm].stock[wood] = 2;
        for id in 1..3 {
            let mut pop = cached.pops[0].clone();
            pop.id += id;
            cached.pops.push(pop);
            let employment = cached.buildings[farm].employment[0].clone();
            cached.buildings[farm].employment.push(employment);
        }
        let mut cold = cached.clone();
        cold.supply_cache = Cache::default();
        cold.supply_cache.0.lock().unwrap().disabled = true;
        let prices = cached.prices_milli.clone();
        let mut cached_ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        let mut cold_ledger = cached_ledger.clone();
        for pop in 0..3 {
            fuel::draw_and_burn(&rules, &mut cached, pop, &prices, &mut cached_ledger).unwrap();
            fuel::draw_and_burn(&rules, &mut cold, pop, &prices, &mut cold_ledger).unwrap();
            assert_eq!(cached, cold);
            assert_eq!(cached_ledger, cold_ledger);
            assert_eq!(
                cached_plan(&rules, &cached, farm, &prices, "supply.protection").unwrap(),
                cold_plan(&rules, &cold, farm, &prices)
            );
        }
        let stats = cached.supply_cache.0.lock().unwrap();
        assert_eq!(stats.target_computations, 1);
        assert_eq!(
            stats.plan_computations, 3,
            "two assigned draws each refresh the changed building"
        );
    }

    #[test]
    fn daily_price_and_owner_draw_paths_match_with_cache_disabled() {
        let (rules, place, _, _) = survival_draw_fixture();
        let mut cached = crate::EconomyState {
            places: vec![place],
            ..Default::default()
        };
        let mut cold = cached.clone();
        cold.places[0].supply_cache = Cache::default();
        cold.places[0].supply_cache.0.lock().unwrap().disabled = true;
        for day in [2, 3] {
            let date = ck_sim::Date {
                year: 768,
                month: 1,
                day,
                hour: 12,
            };
            let actual = crate::run_daily_economy(&rules, &mut cached, date).unwrap();
            let expected = crate::run_daily_economy(&rules, &mut cold, date).unwrap();
            assert_eq!(actual, expected);
            assert_eq!(cached, cold);
        }
    }

    #[test]
    fn opening_seeds_a_fields_tools_without_a_building_reserve() {
        use crate::swap_tests::{add_building, good, own};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 1);
        own(&mut place, farm, 0, 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        place.buildings[farm].units = 100;
        place.buildings[farm].method_levels[method] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                13,
            ));
        let wood = good(&rules, "hardwood");
        let mut no_stock = place.clone();
        let before = no_stock.counters.clone();
        seed_opening_upkeep(&rules, &mut no_stock).unwrap();
        assert_eq!(no_stock.buildings[farm].stock[wood], 1);
        assert_eq!(no_stock.counters, before);
        assert!(no_stock.last_market_orders.is_none());
        place.buildings[farm].stock[wood] = 1;
        assert_eq!(
            crate::no_building_fuel_reserves(&rules, &place, &place.prices_milli)[farm][wood],
            0
        );
        seed_opening_upkeep(&rules, &mut place).unwrap();
        assert_eq!(place.buildings[farm].stock[wood], 1);
    }

    #[test]
    fn opening_gives_a_sea_fishing_level_its_cheapest_gear() {
        use crate::swap_tests::{add_building, good, own};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 1);
        own(&mut place, farm, 0, 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "sea_fishing")
            .unwrap();
        place.buildings[farm].units = 100;
        place.buildings[farm].method_levels[method] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        seed_opening_upkeep(&rules, &mut place).unwrap();
        assert_eq!(place.buildings[farm].stock[good(&rules, "hardwood")], 4);
        assert_eq!(place.buildings[farm].stock[good(&rules, "hemp")], 20);
    }

    #[test]
    fn opening_rounds_tools_once_for_two_half_load_levels() {
        use crate::swap_tests::{add_building, good, own};
        let mut rules = rules();
        let farm_definition = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let method = farm_definition
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        farm_definition.methods[method].jobs[0].places = 5;
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 2);
        own(&mut place, farm, 0, 1);
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        place.buildings[farm].units = 100;
        place.buildings[farm].method_levels[method] = 2;
        for number in 0..2 {
            place.buildings[farm]
                .level_records
                .push(crate::tests::level(
                    number,
                    u32::try_from(method).unwrap(),
                    Some("pasture"),
                    13,
                ));
        }
        seed_opening_upkeep(&rules, &mut place).unwrap();
        assert_eq!(place.buildings[farm].stock[good(&rules, "hardwood")], 1);
    }

    #[test]
    fn opening_picks_the_cheapest_member_that_fits_the_remaining_room() {
        use crate::swap_tests::{add_building, good};
        let mut rules = rules();
        let hemp = good(&rules, "hemp");
        let linen = good(&rules, "linen");
        rules.goods[hemp].volume_ml = 4_000;
        rules.goods[linen].volume_ml = 3_000;
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "sea_fishing")
            .unwrap();
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        let building = &place.buildings[farm];
        let ranked = fuel::class_ranking(
            &rules,
            &place.prices_milli,
            "cordage",
            &BTreeMap::new(),
            false,
        )
        .unwrap();
        assert_eq!(ranked[0], hemp);
        assert_eq!(
            opening_member_with_room(
                &rules,
                building,
                &place.prices_milli,
                "cordage",
                &BTreeMap::new(),
                3_000
            )
            .unwrap(),
            Some((linen, 1))
        );
        assert_eq!(
            opening_member_with_room(
                &rules,
                building,
                &place.prices_milli,
                "cordage",
                &BTreeMap::new(),
                2_999
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn opening_rechecks_an_earlier_purpose_after_a_cheaper_good_arrives() {
        use crate::swap_tests::{add_building, good};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        let wood = good(&rules, "hardwood");
        let peat = good(&rules, "peat");
        place.prices_milli[wood] = 10_000;
        place.prices_milli[peat] = 8_000;
        let farm = add_building(&rules, &mut place, "farm", 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                13,
            ));
        place.buildings[farm].method_levels[method] = 1;
        place.buildings[farm].stock[peat] = 2;
        let purposes = [class("fuel", q(1, 1)), class("tools", q(1, 1))];
        grant_opening_purposes(
            &rules,
            &mut place.buildings[farm],
            &place.prices_milli,
            &purposes,
        )
        .unwrap();
        assert_eq!(place.buildings[farm].stock[wood], 2);
        assert_eq!(place.buildings[farm].stock[peat], 2);
        let plan = plan_stock(
            &rules,
            &place.buildings[farm],
            &place.prices_milli,
            &purposes,
        )
        .unwrap();
        assert_eq!(plan.wants[wood], 0);
    }

    fn survival_draw_fixture() -> (Rules, crate::PlaceState, usize, usize) {
        use crate::swap_tests::{add_building, good, own};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 2);
        own(&mut place, farm, 0, 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        place.buildings[farm].units = 100;
        place.buildings[farm].method_levels[method] = 2;
        for number in 0..2 {
            place.buildings[farm]
                .level_records
                .push(crate::tests::level(
                    number,
                    u32::try_from(method).unwrap(),
                    Some("pasture"),
                    13,
                ));
        }
        let wood = good(&rules, "hardwood");
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].stock.fill(0);
        place.pops[0].stock[wood] = 9;
        place.pops[0].consumption.comfort_milli = 0;
        place.pops[0].consumption.hearth_milli = 600;
        place.dh_months = vec![0; 12];
        place.dh_months[0] = 61_277;
        assert_eq!(
            fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap(),
            9_700
        );
        assert_eq!(
            fuel::comfort_target(&rules, &place, &place.pops[0]).unwrap(),
            1_200
        );
        place.buildings[farm].stock[wood] = 2;
        (rules, place, farm, wood)
    }

    #[test]
    fn opening_fuel_respects_personal_cap_and_assigns_only_surplus_to_comfort() {
        let (mut rules, mut place, _, wood) = survival_draw_fixture();
        rules.goods[wood].pop_limit_milli = 10_000;
        place.pops[0].stock.fill(0);
        place.pops[0].consumption.hearth_milli = 0;
        let land = crate::LandCounts {
            land_cells: BTreeMap::from([("forest".to_owned(), 1)]),
            ..Default::default()
        };
        fuel::seed_starting_fuel(&rules, &mut place, &land).unwrap();
        assert_eq!(place.pops[0].stock[wood], 10);
        assert_eq!(place.pops[0].consumption.comfort_milli, 300);
    }

    #[test]
    fn opening_fuel_tops_up_after_the_named_population_is_installed() {
        let (rules, mut place, _, wood) = survival_draw_fixture();
        place.pops[0].stock.fill(0);
        place.pops[0].consumption.hearth_milli = 0;
        let land = crate::LandCounts {
            land_cells: BTreeMap::from([("forest".to_owned(), 1)]),
            ..Default::default()
        };
        fuel::seed_starting_fuel(&rules, &mut place, &land).unwrap();
        let before = place.pops[0].stock[wood];
        place.pops[0].dependents = 1;
        fuel::seed_starting_fuel(&rules, &mut place, &land).unwrap();
        assert!(place.pops[0].stock[wood] > before);
        let holding = fuel::fuel_holding(&rules, &place.pops[0].stock, 0).unwrap();
        let target = fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap()
            + fuel::comfort_target(&rules, &place, &place.pops[0]).unwrap();
        assert!(holding >= target && holding < target + 1000);
    }

    #[test]
    fn later_survival_draw_is_bounded_by_stock_and_personal_room() {
        let (mut rules, mut place, farm, wood) = survival_draw_fixture();
        place.dh_months[0] = 100_000;
        place.pops[0].consumption.hearth_milli = 0;
        let prices = place.prices_milli.clone();
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        let mut stock_limited = place.clone();
        stock_limited.buildings[farm].stock[wood] = 1;
        fuel::draw_and_burn(&rules, &mut stock_limited, 0, &prices, &mut ledger).unwrap();
        assert_eq!(stock_limited.buildings[farm].stock[wood], 0);

        rules.goods[wood].pop_limit_milli = 10_000;
        let mut room_limited = place;
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        fuel::draw_and_burn(&rules, &mut room_limited, 0, &prices, &mut ledger).unwrap();
        assert_eq!(room_limited.buildings[farm].stock[wood], 1);
    }

    #[test]
    fn later_survival_draw_uses_unassigned_before_assigned_stock() {
        let (rules, mut place, farm, wood) = survival_draw_fixture();
        place.buildings[farm].stock[wood] = 3;
        let prices = place.prices_milli.clone();
        let (_, protected) = crate::building_supply_protection(&rules, &place, &prices).unwrap();
        assert_eq!(protected[farm][wood], 2);
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        fuel::draw_and_burn(&rules, &mut place, 0, &prices, &mut ledger).unwrap();
        assert_eq!(place.buildings[farm].stock[wood], 2);
    }

    #[test]
    fn owner_survival_draw_takes_assigned_wood_but_not_a_second_load_for_comfort() {
        let (rules, mut place, farm, wood) = survival_draw_fixture();
        let mut opened_pantry = place.clone();
        opened_pantry.buildings[farm]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), 500);
        let mut live = crate::EconomyState {
            places: vec![place.clone()],
            ..Default::default()
        };
        crate::run_daily_economy(
            &rules,
            &mut live,
            ck_sim::Date {
                year: 768,
                month: 1,
                day: 2,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(
            live.places[0].buildings[farm].stock[wood], 1,
            "live noon must not draw the second assigned load for comfort"
        );
        assert_eq!(live.places[0].pops[0].consumption.comfort_milli, 900);
        let prices = place.prices_milli.clone();
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        fuel::draw_and_burn(&rules, &mut place, 0, &prices, &mut ledger).unwrap();
        assert_eq!(
            place.buildings[farm].stock[wood], 1,
            "only one assigned load is needed for survival"
        );
        assert_eq!(place.pops[0].consumption.comfort_milli, 900);
        let mut pantry_ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        fuel::draw_and_burn(&rules, &mut opened_pantry, 0, &prices, &mut pantry_ledger).unwrap();
        assert_eq!(
            opened_pantry.buildings[farm].recipe_state.pantry_milli["hardwood"],
            500
        );
        assert_eq!(opened_pantry.buildings[farm].stock[wood], 1);
        let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let targets = annual_targets(
            &rules,
            definition,
            &place.buildings[farm],
            place.supply_year,
            &prices,
        )
        .unwrap();
        let plan = plan_stock(&rules, &place.buildings[farm], &prices, &targets).unwrap();
        assert_eq!(plan.wants[wood], 1, "the drawn tool load is ordered again");
    }

    #[test]
    fn opening_seeds_recipe_milk_even_when_the_building_has_its_own_cows() {
        use crate::swap_tests::{add_building, good};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = add_building(&rules, &mut place, "farm", 3);
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        for (number, id) in ["butter_making", "milking", "cattle_herding"]
            .into_iter()
            .enumerate()
        {
            let method = def
                .methods
                .iter()
                .position(|method| method.id == id)
                .unwrap();
            place.buildings[farm].method_levels[method] = 1;
            place.buildings[farm]
                .level_records
                .push(crate::tests::level(
                    u32::try_from(number).unwrap(),
                    u32::try_from(method).unwrap(),
                    None,
                    13,
                ));
        }
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        place.buildings[farm].herds[cattle] = 1;
        seed_opening_upkeep(&rules, &mut place).unwrap();
        assert!(
            place.buildings[farm].stock[good(&rules, "cow_milk")]
                + place.buildings[farm].stock[good(&rules, "sheep_milk")]
                > 0
        );
    }

    #[test]
    fn opening_batched_grants_match_one_unit_reallocation() {
        use crate::swap_tests::{add_building, good};
        let rules = rules();
        let mut place = crate::swap_tests::place(&rules, 1);
        let wood = good(&rules, "hardwood");
        let peat = good(&rules, "peat");
        let farm = add_building(&rules, &mut place, "farm", 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        place.buildings[farm].method_levels[method] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                13,
            ));
        let prices = &place.prices_milli;
        for initial_wood in 0..=2 {
            for initial_peat in 0..=2 {
                for fuel_target in 0..=3 {
                    let purposes = [class("fuel", q(fuel_target, 1)), class("tools", q(1, 1))];
                    let mut expected = place.buildings[farm].clone();
                    expected.stock[wood] = initial_wood;
                    expected.stock[peat] = initial_peat;
                    let mut actual = expected.clone();
                    for _ in 0..50 {
                        let mut stock = expected.stock.clone();
                        let mut pantry = vec![q(0, 1); rules.goods.len()];
                        let assigned =
                            assign(&rules, prices, &mut stock, &mut pantry, &purposes).unwrap();
                        let capacity = crate::store_capacity_ml(&rules, &expected).unwrap();
                        let mut next = None;
                        for (purpose, assignment) in purposes.iter().zip(assigned) {
                            if assignment.shortfall <= q(0, 1) {
                                continue;
                            }
                            let Input::Class { id, quality } = &purpose.input else {
                                unreachable!()
                            };
                            next = opening_member_with_room(
                                &rules, &expected, prices, id, quality, capacity,
                            )
                            .unwrap();
                            if next.is_some() {
                                break;
                            }
                        }
                        let Some((good, _)) = next else { break };
                        expected.stock[good] += 1;
                    }
                    grant_opening_purposes(&rules, &mut actual, prices, &purposes).unwrap();
                    assert_eq!(
                        actual.stock, expected.stock,
                        "wood {initial_wood}, peat {initial_peat}, fuel {fuel_target}"
                    );
                }
            }
        }
    }

    #[test]
    fn opening_fills_recipe_fuel_before_tools_with_the_same_good() {
        use crate::swap_tests::{add_building, good};
        let mut rules = rules();
        // Brushwood is the cheapest fuel per unit (CK-495); this case is written for hardwood and peat.
        crate::fixtures::without_brushwood_fuel(&mut rules);
        let mut place = crate::swap_tests::place(&rules, 1);
        let wood = good(&rules, "hardwood");
        let peat = good(&rules, "peat");
        place.prices_milli[wood] = 10_000;
        place.prices_milli[peat] = 100_000;
        let farm = add_building(&rules, &mut place, "farm", 1);
        let method = rules
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|method| method.id == "mixed_farming")
            .unwrap();
        place.buildings[farm].method_levels[method] = 1;
        place.buildings[farm]
            .level_records
            .push(crate::tests::level(
                0,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                13,
            ));
        place.buildings[farm].stock[wood] = 1;
        let purposes = [class("fuel", q(2, 1)), class("tools", q(1, 1))];
        grant_opening_purposes(
            &rules,
            &mut place.buildings[farm],
            &place.prices_milli,
            &purposes,
        )
        .unwrap();
        assert_eq!(place.buildings[farm].stock[wood], 3);
        let plan = plan_stock(
            &rules,
            &place.buildings[farm],
            &place.prices_milli,
            &purposes,
        )
        .unwrap();
        assert_eq!((plan.protected[wood], plan.wants[wood]), (3, 0));
    }

    #[test]
    fn a_fractional_tool_shortfall_orders_a_whole_load() {
        let rules = rules();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let input = class("tools", q(1, 10)).input;
        assert_eq!(
            order(&rules, &prices, &input, &q(1, 10)).unwrap(),
            Some((wood, 1))
        );
        assert_eq!(order(&rules, &prices, &input, &q(0, 1)).unwrap(), None);
    }

    #[test]
    fn a_building_row_has_one_owner_selected_by_remaining_budget() {
        assert_eq!(choose_payer(&[500, 500, 0], &[5, 5, 100]).unwrap(), Some(0));
        assert_eq!(
            choose_payer(&[500, 500, 0], &[5, 12, 100]).unwrap(),
            Some(1)
        );
        assert_eq!(choose_payer(&[0, 0], &[10, 10]).unwrap(), None);
        assert!(choose_payer(&[1], &[]).is_err());
    }

    #[test]
    fn forecast_charges_exhausted_substitutes_and_not_opened_pantry_twice() {
        let rules = rules();
        let hemp = rules
            .goods
            .iter()
            .position(|good| good.id == "hemp")
            .unwrap();
        let linen = rules
            .goods
            .iter()
            .position(|good| good.id == "linen")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut stock = vec![0; rules.goods.len()];
        let mut pantry = vec![q(0, 1); rules.goods.len()];
        stock[hemp] = 1;
        stock[linen] = 1;
        let (drawn, cost) = forecast_draw(
            &rules,
            &prices,
            &mut stock,
            &mut pantry,
            "cordage",
            &BTreeMap::new(),
            &q(2, 1),
        )
        .unwrap();
        assert_eq!(
            (drawn[hemp].clone(), drawn[linen].clone(), cost),
            (q(1, 1), q(1, 1), 150)
        );
        stock[hemp] = 1;
        let (_, first) = forecast_draw(
            &rules,
            &prices,
            &mut stock,
            &mut pantry,
            "cordage",
            &BTreeMap::new(),
            &q(1, 10),
        )
        .unwrap();
        let (_, second) = forecast_draw(
            &rules,
            &prices,
            &mut stock,
            &mut pantry,
            "cordage",
            &BTreeMap::new(),
            &q(1, 10),
        )
        .unwrap();
        assert_eq!((first, second), (30, 0));
        pantry[hemp] = q(9996, 10000);
        stock[hemp] = 1;
        let (_, rounded_cost) = forecast_draw(
            &rules,
            &prices,
            &mut stock,
            &mut pantry,
            "cordage",
            &BTreeMap::new(),
            &q(9991, 10000),
        )
        .unwrap();
        assert_eq!(rounded_cost, 30);
    }

    #[test]
    fn a_paused_butter_level_keeps_full_staffing_annual_targets() {
        let mut rules = rules();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let definition = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let butter = definition
            .methods
            .iter()
            .position(|method| method.id == "butter_making")
            .unwrap();
        let building = &mut state.places[0].buildings[0];
        building.level_records[0].method = u32::try_from(butter).unwrap();
        building.level_records[0].paused = true;
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let targets = annual_targets(&rules, definition, building, 769, &prices).unwrap();
        let target = |class: &str| {
            targets
                .iter()
                .find(|purpose| matches!(&purpose.input, Input::Class { id, .. } if id == class))
                .unwrap()
                .target
                .clone()
        };
        assert_eq!(target("milk"), q(45625, 4));
        assert_eq!(target("salt"), q(1825, 4) / q(8, 5));
        assert_eq!(target("tools"), q(1, 10));
        assert_eq!(target("container"), q(73, 16));
    }

    #[test]
    fn a_load_is_reserved_once_even_if_the_target_needs_only_part() {
        let rules = rules();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut stock = vec![0; rules.goods.len()];
        let mut pantry = vec![q(0, 1); rules.goods.len()];
        stock[wood] = 2;
        let assigned = assign(
            &rules,
            &prices,
            &mut stock,
            &mut pantry,
            &[
                class("fuel", q(1, 2)),
                class("fuel", q(1, 1)),
                class("tools", q(1, 1)),
            ],
        )
        .unwrap();
        assert_eq!(
            (
                assigned[0].stock[wood],
                assigned[1].stock[wood],
                assigned[2].stock[wood]
            ),
            (1, 1, 0)
        );
        assert_eq!(assigned[2].shortfall, q(1, 1));
    }

    #[test]
    fn recipe_input_claims_stock_before_tools_without_a_fuel_reserve() {
        let mut rules = rules();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let building = &mut state.places[0].buildings[0];
        building.stock.fill(0);
        building.stock[wood] = 1;
        let result = plan_stock(
            &rules,
            building,
            &prices,
            &[class("fuel", q(1, 1)), class("tools", q(1, 1))],
        )
        .unwrap();
        assert_eq!((result.protected[wood], result.wants[wood]), (1, 1));
    }

    #[test]
    fn direct_milk_is_not_also_reserved_for_butter() {
        let rules = rules();
        let cow = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let mut stock = vec![0; rules.goods.len()];
        let mut pantry = vec![q(0, 1); rules.goods.len()];
        stock[cow] = 1;
        let assigned = assign(
            &rules,
            &prices,
            &mut stock,
            &mut pantry,
            &[
                Purpose {
                    input: Input::Good(cow),
                    target: q(1, 1),
                },
                class("milk", q(1, 1)),
            ],
        )
        .unwrap();
        assert_eq!(assigned[0].stock[cow], 1);
        assert_eq!(assigned[1].shortfall, q(1, 1));
    }
}
