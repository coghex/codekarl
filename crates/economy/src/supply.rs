//! Ordered annual assignment of building stock to input purposes.

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::exact_ratio::ExactRatio;

use num_bigint::BigInt;

use crate::{
    DataError, Rules,
    daily_recipe::keeping::{has_keeping, is_fresh, is_keeping},
    fuel, missing_data, recipe,
};

pub(crate) mod group;

/// Runtime identity for one immutable set of rules; never serialized.
#[derive(Debug, Default)]
pub struct RulesIdentity(std::sync::Arc<RulesIdentityInner>);

#[derive(Debug, Default)]
struct RulesIdentityInner {
    class_index: std::sync::OnceLock<crate::rules_class_index::RulesClassIndex>,
    /// The rules for forecasts, where they differ from these (CK-877).
    judging: std::sync::OnceLock<Option<Box<Rules>>>,
}

impl RulesIdentity {
    #[inline]
    pub(crate) fn class_index(&self, rules: &Rules) -> &crate::rules_class_index::RulesClassIndex {
        self.0
            .class_index
            .get_or_init(|| crate::rules_class_index::RulesClassIndex::build(rules))
    }

    pub(crate) fn judging<'a>(&'a self, rules: &'a Rules) -> &'a Rules {
        let judging = (self.0.judging).get_or_init(|| crate::to_order::for_judging(rules));
        judging.as_deref().unwrap_or(rules)
    }
}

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

#[cfg(any(test, feature = "test-fixtures"))]
impl Cache {
    /// Resets and disables this cache for cold-oracle comparison tests.
    pub(crate) fn test_reset_disabled(&mut self) {
        *self = Self::default();
        if let Ok(mut state) = self.0.lock() {
            state.disabled = true;
        }
    }
}

impl PartialEq for Cache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for Cache {}

#[derive(Debug, Default)]
struct CacheState {
    rules: Option<std::sync::Arc<RulesIdentityInner>>,
    /// Two-slot MRU per building so alternating `day_prices` and live `prices_milli`
    /// across noon, supper, views, and trader looks never thrash each other.
    buildings: Vec<[Option<CachedBuilding>; 2]>,
    /// Per-building memoization for year-768 base-price annual targets (`building_target_cap`).
    base_targets: Vec<Option<(TargetsKey, std::sync::Arc<Vec<Purpose>>)>>,
    /// Per-building memoization for `projected_milk_food` used by noon/supper views.
    milk_food: Vec<Option<(MilkFoodKey, u64)>>,
    #[cfg(any(test, feature = "test-fixtures"))]
    disabled: bool,
    #[cfg(test)]
    target_computations: usize,
    #[cfg(test)]
    plan_computations: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MilkFoodStockKey {
    Exact {
        stock: Vec<u64>,
        communal: Option<Vec<u64>>,
    },
    /// Where the recipes that were reckoned never read stock: the forecast only mutates `stock[i]` via `checked_add(made)`.
    /// Reusing the cached value is exact iff `building.stock.len() == added.len()` and
    /// `building.stock[i].checked_add(added[i]).is_some()` for every good.
    OutputBounds(Vec<u64>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MilkFoodLevelKey {
    method: u32,
    ground: Option<String>,
    boat: Option<u32>,
    paused: bool,
    ore_factor_pm: u16,
    weight_pm: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MilkFoodSpoiledInputs {
    spoiled_milli: BTreeMap<String, u64>,
    spoiled_fractions: BTreeMap<String, crate::RecipeFraction>,
}

/// What else the forecast reads where a milking method does other work too, so that the whole building is reckoned.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MilkFoodOtherWork {
    employment_jobs: Vec<BTreeMap<String, u64>>,
    herd_grazing_sums: Vec<u64>,
    fleece: BTreeMap<String, u64>,
    work_in_hand: BTreeMap<String, crate::WorkInHand>,
    pantry_milli: BTreeMap<String, u64>,
    pantry_fractions: BTreeMap<String, crate::RecipeFraction>,
    /// Populated only when `pantry_milli`, `pantry_fractions`, or `work_in_hand` is non-empty,
    /// because `projected_milk_food` only touches `spoiled_*` during pantry expiry or discarded work.
    spoiled_inputs: Option<MilkFoodSpoiledInputs>,
}

impl MilkFoodOtherWork {
    fn from_building(building: &crate::BuildingState) -> Self {
        let state = &building.recipe_state;
        let has_spoilable_state = !state.pantry_milli.is_empty()
            || !state.pantry_fractions.is_empty()
            || !state.work_in_hand.is_empty();
        Self {
            employment_jobs: building
                .employment
                .iter()
                .map(|entry| entry.jobs.clone())
                .collect(),
            herd_grazing_sums: building.herd_grazing_sums.clone(),
            fleece: state.fleece.clone(),
            work_in_hand: state.work_in_hand.clone(),
            pantry_milli: state.pantry_milli.clone(),
            pantry_fractions: state.pantry_fractions.clone(),
            spoiled_inputs: has_spoilable_state.then(|| MilkFoodSpoiledInputs {
                spoiled_milli: state.spoiled_milli.clone(),
                spoiled_fractions: state.spoiled_fractions.clone(),
            }),
        }
    }

    fn matches(&self, building: &crate::BuildingState) -> bool {
        let state = &building.recipe_state;
        self.herd_grazing_sums == building.herd_grazing_sums
            && self.employment_jobs.len() == building.employment.len()
            && self
                .employment_jobs
                .iter()
                .zip(&building.employment)
                .all(|(jobs, entry)| *jobs == entry.jobs)
            && self.fleece == state.fleece
            && self.work_in_hand == state.work_in_hand
            && self.pantry_milli == state.pantry_milli
            && self.pantry_fractions == state.pantry_fractions
            && self.spoiled_inputs.as_ref().is_none_or(|inputs| {
                inputs.spoiled_milli == state.spoiled_milli
                    && inputs.spoiled_fractions == state.spoiled_fractions
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MilkFoodKey {
    year: u16,
    month: u8,
    kind: String,
    form: crate::BuildingForm,
    units: u32,
    levels: u32,
    method_levels: Vec<u32>,
    level_records: Vec<MilkFoodLevelKey>,
    herds: Vec<u64>,
    conditions: crate::herd_condition::Conditions,
    culture: Option<String>,
    /// None where the milk stands alone (`recipe::milk_stands_alone`).
    other_work: Option<MilkFoodOtherWork>,
    stock_key: MilkFoodStockKey,
}

impl MilkFoodKey {
    fn from_building(
        building: &crate::BuildingState,
        year: u16,
        month: u8,
        stands_alone: bool,
        uses_stock: bool,
        added_stock: Vec<u64>,
    ) -> Self {
        let stock_key = if uses_stock && !stands_alone {
            MilkFoodStockKey::Exact {
                stock: building.stock.clone(),
                communal: building
                    .storehouse_accounts
                    .as_ref()
                    .map(|a| a.communal.clone()),
            }
        } else {
            MilkFoodStockKey::OutputBounds(added_stock)
        };
        Self {
            year,
            month,
            kind: building.kind.clone(),
            form: building.form,
            units: building.units,
            levels: building.levels,
            method_levels: building.method_levels.clone(),
            level_records: building
                .level_records
                .iter()
                .map(|r| MilkFoodLevelKey {
                    method: r.method,
                    ground: r.ground.clone(),
                    boat: r.boat,
                    paused: r.paused,
                    ore_factor_pm: r.ore_factor_pm,
                    weight_pm: r.weight_pm,
                })
                .collect(),
            herds: building.herds.clone(),
            conditions: building.recipe_state.conditions.clone(),
            culture: building.recipe_state.culture.clone(),
            other_work: (!stands_alone).then(|| MilkFoodOtherWork::from_building(building)),
            stock_key,
        }
    }

    fn matches(&self, building: &crate::BuildingState, year: u16, month: u8) -> bool {
        self.year == year
            && self.month == month
            && self.form == building.form
            && self.units == building.units
            && self.levels == building.levels
            && self.kind == building.kind
            && self.method_levels == building.method_levels
            && self.herds == building.herds
            && self.conditions == building.recipe_state.conditions
            && self.level_records.len() == building.level_records.len()
            && self
                .level_records
                .iter()
                .zip(&building.level_records)
                .all(|(k, r)| {
                    k.method == r.method
                        && k.ground == r.ground
                        && k.boat == r.boat
                        && k.paused == r.paused
                        && k.ore_factor_pm == r.ore_factor_pm
                        && k.weight_pm == r.weight_pm
                })
            && self.culture == building.recipe_state.culture
            && self
                .other_work
                .as_ref()
                .is_none_or(|other| other.matches(building))
            && match &self.stock_key {
                MilkFoodStockKey::Exact { stock, communal } => {
                    *stock == building.stock
                        && communal.as_deref()
                            == building
                                .storehouse_accounts
                                .as_ref()
                                .map(|a| a.communal.as_slice())
                }
                MilkFoodStockKey::OutputBounds(added) => {
                    building.stock.len() == added.len()
                        && building
                            .stock
                            .iter()
                            .zip(added)
                            .all(|(&held, &made)| held.checked_add(made).is_some())
                }
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TargetsKey {
    kind: String,
    form: crate::BuildingForm,
    units: u32,
    storage_levels: u32,
    levels: Vec<u32>,
    /// Each level's distance factor and its weight (CK-740).
    ore_factors: Vec<(u16, u16)>,
    /// Each level's boat and its way (CK-741).
    boats: Vec<Option<(u32, Option<crate::boat_wear::BoatWay>)>>,
    year: u16,
    prices: Vec<u64>,
    condition_value: u32,
    recovery_carry: ExactRatio,
    repair_intent: Option<crate::building_condition::RepairIntent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlanKey {
    stock: Vec<u64>,
    pantry: BTreeMap<String, u64>,
    fractions: BTreeMap<String, crate::RecipeFraction>,
    repair_reserve: BTreeMap<
        crate::building_condition::RepairSource,
        BTreeMap<u32, crate::building_condition::RepairReserveLot>,
    >,
}

#[derive(Debug)]
struct CachedBuilding {
    key: TargetsKey,
    targets: BuildingTargets,
    plan: Option<(PlanKey, std::sync::Arc<StockPlan>)>,
    /// Made when a workshop is first asked for them.
    materials: Option<std::sync::Arc<BTreeSet<usize>>>,
    /// Those and the containers of the recipes, made when an owner first supplies the building.
    supplies: Option<std::sync::Arc<BTreeSet<usize>>>,
    /// The purposes without those of the keeping recipes, made at the first meal.
    without_keeping: WithoutKeeping,
}

#[derive(Debug)]
enum WithoutKeeping {
    NotReckoned,
    /// No level of the building has a keeping recipe.
    NoKeeper,
    Targets(BuildingTargets),
}

fn boat_key(level: &crate::LevelRecord) -> Option<(u32, Option<crate::boat_wear::BoatWay>)> {
    level.boat.map(|kind| (kind, level.boat_wear.way))
}

impl TargetsKey {
    fn matches(&self, building: &crate::BuildingState, year: u16, prices: &[u64]) -> bool {
        self.year == year
            && self.form == building.form
            && self.units == building.units
            && self.storage_levels == building.levels
            && self.kind == building.kind
            && self.prices.as_slice() == prices
            && self.levels.len() == building.level_records.len()
            && self.ore_factors.len() == building.level_records.len()
            && self
                .levels
                .iter()
                .zip(&building.level_records)
                .all(|(&m, rec)| m == rec.method)
            && self
                .ore_factors
                .iter()
                .zip(&building.level_records)
                .all(|(&o, rec)| o == (rec.ore_factor_pm, rec.weight_pm))
            && self.condition_value == building.condition.value
            && self.recovery_carry == building.condition.recovery_carry
            && self
                .boats
                .iter()
                .zip(&building.level_records)
                .all(|(&boat, rec)| boat == boat_key(rec))
            && self.repair_intent == building.condition.repair_intent
    }

    fn from_building(building: &crate::BuildingState, year: u16, prices: &[u64]) -> Self {
        Self {
            kind: building.kind.clone(),
            form: building.form,
            units: building.units,
            storage_levels: building.levels,
            levels: building
                .level_records
                .iter()
                .map(|level| level.method)
                .collect(),
            ore_factors: building
                .level_records
                .iter()
                .map(|level| (level.ore_factor_pm, level.weight_pm))
                .collect(),
            boats: building.level_records.iter().map(boat_key).collect(),
            year,
            prices: prices.to_vec(),
            condition_value: building.condition.value,
            recovery_carry: building.condition.recovery_carry.clone(),
            repair_intent: building.condition.repair_intent.clone(),
        }
    }
}

impl PlanKey {
    fn matches(&self, building: &crate::BuildingState) -> bool {
        self.stock == building.stock
            && self.pantry == building.recipe_state.pantry_milli
            && self.fractions == building.recipe_state.pantry_fractions
            && self.repair_reserve == building.condition.repair_reserve
    }

    fn from_building(building: &crate::BuildingState) -> Self {
        Self {
            stock: building.stock.clone(),
            pantry: building.recipe_state.pantry_milli.clone(),
            fractions: building.recipe_state.pantry_fractions.clone(),
            repair_reserve: building.condition.repair_reserve.clone(),
        }
    }
}

/// A building's purposes for the year: those of its recipes first, then its upkeep.
#[derive(Debug)]
struct BuildingTargets {
    purposes: Vec<Purpose>,
    groups: Vec<group::Group>,
    recipe_count: usize,
}

/// Look up the same planner result for the exact building view at this read.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn cached_plan(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
    missing_entry: &str,
) -> Result<StockPlan, DataError> {
    cached_plan_arc(rules, place, index, prices, missing_entry).map(|plan| (*plan).clone())
}

/// Shared reference to the cached planner result (zero-allocation hit path).
pub(crate) fn cached_plan_arc(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
    missing_entry: &str,
) -> Result<std::sync::Arc<StockPlan>, DataError> {
    cached_plan_arc_for_building(
        rules,
        place,
        &place.buildings[index],
        index,
        prices,
        missing_entry,
    )
}

/// Shared reference to the cached planner result for an explicit building view (e.g. a single
/// lock-masked [`crate::BuildingState`] without cloning the whole [`crate::PlaceState`]).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn cached_plan_arc_for_building(
    rules: &Rules,
    place: &crate::PlaceState,
    building: &crate::BuildingState,
    index: usize,
    prices: &[u64],
    missing_entry: &str,
) -> Result<std::sync::Arc<StockPlan>, DataError> {
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(any(test, feature = "test-fixtures"))]
    if cache.disabled {
        let cold = building_targets_for_building(
            rules,
            building,
            place.supply_year,
            prices,
            missing_entry,
        )?;
        return cold.plan(rules, building, prices).map(std::sync::Arc::new);
    }
    let entry = cache.building_for(
        rules,
        building,
        place.supply_year,
        index,
        prices,
        missing_entry,
    )?;
    if let Some((cached_view, plan)) = &entry.plan
        && cached_view.matches(building)
    {
        return Ok(std::sync::Arc::clone(plan));
    }
    let plan = std::sync::Arc::new(entry.targets.plan(rules, building, prices)?);
    entry.plan = Some((
        PlanKey::from_building(building),
        std::sync::Arc::clone(&plan),
    ));
    #[cfg(test)]
    {
        cache.plan_computations += 1;
    }
    Ok(plan)
}

/// Every good that a recipe of the building's standing levels takes, containers left out (CK-687).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn workshop_materials(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
) -> Result<std::sync::Arc<BTreeSet<usize>>, DataError> {
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(any(test, feature = "test-fixtures"))]
    if cache.disabled {
        let cold = building_targets(rules, place, index, prices, "supply.materials")?;
        return cold.materials(rules, prices).map(std::sync::Arc::new);
    }
    let entry = cache.building(rules, place, index, prices, "supply.materials")?;
    if let Some(materials) = &entry.materials {
        return Ok(std::sync::Arc::clone(materials));
    }
    let materials = std::sync::Arc::new(entry.targets.materials(rules, prices)?);
    entry.materials = Some(std::sync::Arc::clone(&materials));
    Ok(materials)
}

/// Every good that a recipe of the building's standing levels takes or is packed in (CK-782).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn recipe_supplies(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
) -> Result<std::sync::Arc<BTreeSet<usize>>, DataError> {
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(any(test, feature = "test-fixtures"))]
    if cache.disabled {
        let cold = building_targets(rules, place, index, prices, "supply.supplies")?;
        return cold.supplies(rules, prices).map(std::sync::Arc::new);
    }
    let entry = cache.building(rules, place, index, prices, "supply.supplies")?;
    if let Some(supplies) = &entry.supplies {
        return Ok(std::sync::Arc::clone(supplies));
    }
    let supplies = std::sync::Arc::new(entry.targets.supplies(rules, prices)?);
    entry.supplies = Some(std::sync::Arc::clone(&supplies));
    Ok(supplies)
}

/// The building's plan if its keeping recipes asked for nothing (CK-793), or none if its levels have no such recipe.
pub(crate) fn plan_without_keeping(
    rules: &Rules,
    place: &crate::PlaceState,
    building: &crate::BuildingState,
    index: usize,
    prices: &[u64],
) -> Result<Option<StockPlan>, DataError> {
    let entry_name = "supply.keeping";
    let year = place.supply_year;
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let targets = &mut cache
        .building_for(rules, building, year, index, prices, entry_name)?
        .without_keeping;
    if matches!(targets, WithoutKeeping::NotReckoned) {
        *targets = targets_without_keeping(rules, year, building, prices, entry_name)?;
    }
    match targets {
        WithoutKeeping::Targets(targets) => targets.plan(rules, building, prices).map(Some),
        WithoutKeeping::NotReckoned | WithoutKeeping::NoKeeper => Ok(None),
    }
}

/// Whether there is any food that keeps among these units.
#[must_use]
pub fn holds_lasting_food(rules: &Rules, units: &[u64]) -> bool {
    let mut held = rules.goods.iter().zip(units);
    held.any(|(good, &units)| units > 0 && is_lasting_food(good))
}

fn is_lasting_food(good: &crate::Good) -> bool {
    good.kcal > 0 && !is_fresh(good)
}

/// The whole units of food that keeps which the building's plan for the year gives to its recipes, before anything goes to its upkeep
/// (CK-795). `building` is the place's, as it stands or without what is held in it.
///
/// # Errors
/// Returns an error when the building's plan for the year cannot be made.
pub fn recipe_food(
    rules: &Rules,
    place: &crate::PlaceState,
    building: &crate::BuildingState,
    index: usize,
    prices: &[u64],
) -> Result<Vec<u64>, DataError> {
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let year = place.supply_year;
    let targets = &cache
        .building_for(rules, building, year, index, prices, "supply.recipe_food")?
        .targets;
    let mut units = targets.plan_recipes(rules, building, prices)?.protected;
    for (units, good) in units.iter_mut().zip(&rules.goods) {
        if !is_lasting_food(good) {
            *units = 0;
        }
    }
    Ok(units)
}

fn targets_without_keeping(
    rules: &Rules,
    supply_year: u16,
    building: &crate::BuildingState,
    prices: &[u64],
    missing_entry: &str,
) -> Result<WithoutKeeping, DataError> {
    let definition = definition_of(rules, building, missing_entry)?;
    let keeps = building.level_records.iter().any(|level| {
        let method = definition.methods.get(level.method as usize);
        method.is_some_and(|method| has_keeping(rules, method))
    });
    if !keeps {
        return Ok(WithoutKeeping::NoKeeper);
    }
    let mut definition = definition.clone();
    for method in &mut definition.methods {
        method.recipes.retain(|recipe| !is_keeping(rules, recipe));
    }
    targets_by(rules, supply_year, building, &definition, prices).map(WithoutKeeping::Targets)
}

/// Memoized `recipe::projected_milk_food` stored in `place.supply_cache`.
///
/// # Errors
/// Returns an error when saved building or rule dimensions are inconsistent.
pub(crate) fn cached_projected_milk_food(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    year: u16,
    month: u8,
) -> Result<u64, DataError> {
    let building = place
        .buildings
        .get(index)
        .ok_or_else(|| missing_data("recipe.projection".into(), "unknown building index"))?;
    // The milk is forecast by the rules for forecasts, and so is what its entry rests on. The cache itself belongs to the real ones (CK-877).
    let definition = rules
        .judging()
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("recipe.projection".into(), "unknown building"))?;
    let mut has_milk = false;
    let mut uses_stock = false;
    for record in &building.level_records {
        if let Some(method) = definition.methods.get(record.method as usize) {
            for r in &method.recipes {
                if matches!(r.input, crate::RecipeInput::Milk(_)) {
                    has_milk = true;
                }
                if matches!(
                    r.input,
                    crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
                ) || !r.extra_inputs.is_empty()
                {
                    uses_stock = true;
                }
            }
        }
    }
    if !has_milk {
        return Ok(0);
    }
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(any(test, feature = "test-fixtures"))]
    if cache.disabled {
        return recipe::projected_milk_food(rules, building, year, month);
    }
    if cache
        .rules
        .as_ref()
        .is_none_or(|previous| !std::sync::Arc::ptr_eq(previous, &rules.supply_rules_identity.0))
    {
        cache.buildings.clear();
        cache.base_targets.clear();
        cache.milk_food.clear();
        cache.rules = Some(std::sync::Arc::clone(&rules.supply_rules_identity.0));
    }
    if cache.milk_food.len() <= index {
        cache.milk_food.resize_with(index + 1, || None);
    }
    if let Some((key, value)) = &cache.milk_food[index]
        && key.matches(building, year, month)
    {
        return Ok(*value);
    }
    let (value, added_stock) =
        recipe::projected_milk_food_with_added(rules, building, year, month)?;
    cache.milk_food[index] = Some((
        MilkFoodKey::from_building(
            building,
            year,
            month,
            recipe::milk_stands_alone(definition, building),
            uses_stock,
            added_stock,
        ),
        value,
    ));
    Ok(value)
}

/// Memoized year-768 base-price annual targets for `building_target_cap` in `place.supply_cache`.
pub(crate) fn cached_base_annual_targets(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    definition: &crate::BuildingType,
    base_prices: &[u64],
) -> Result<std::sync::Arc<Vec<Purpose>>, DataError> {
    let building = &place.buildings[index];
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(any(test, feature = "test-fixtures"))]
    if cache.disabled {
        return annual_targets(rules, definition, building, 768, base_prices)
            .map(std::sync::Arc::new);
    }
    if cache
        .rules
        .as_ref()
        .is_none_or(|previous| !std::sync::Arc::ptr_eq(previous, &rules.supply_rules_identity.0))
    {
        cache.buildings.clear();
        cache.base_targets.clear();
        cache.milk_food.clear();
        cache.rules = Some(std::sync::Arc::clone(&rules.supply_rules_identity.0));
    }
    if cache.base_targets.len() <= index {
        cache.base_targets.resize_with(index + 1, || None);
    }
    if let Some((key, targets)) = &cache.base_targets[index]
        && key.matches(building, 768, base_prices)
    {
        return Ok(std::sync::Arc::clone(targets));
    }
    let targets = std::sync::Arc::new(annual_targets(
        rules,
        definition,
        building,
        768,
        base_prices,
    )?);
    cache.base_targets[index] = Some((
        TargetsKey::from_building(building, 768, base_prices),
        std::sync::Arc::clone(&targets),
    ));
    Ok(targets)
}

impl CacheState {
    /// The building's entry, made anew if anything its year of work depends on has changed.
    fn building(
        &mut self,
        rules: &Rules,
        place: &crate::PlaceState,
        index: usize,
        prices: &[u64],
        missing_entry: &str,
    ) -> Result<&mut CachedBuilding, DataError> {
        self.building_for(
            rules,
            &place.buildings[index],
            place.supply_year,
            index,
            prices,
            missing_entry,
        )
    }

    fn building_for(
        &mut self,
        rules: &Rules,
        building: &crate::BuildingState,
        supply_year: u16,
        index: usize,
        prices: &[u64],
        missing_entry: &str,
    ) -> Result<&mut CachedBuilding, DataError> {
        if self.rules.as_ref().is_none_or(|previous| {
            !std::sync::Arc::ptr_eq(previous, &rules.supply_rules_identity.0)
        }) {
            self.buildings.clear();
            self.base_targets.clear();
            self.milk_food.clear();
            self.rules = Some(std::sync::Arc::clone(&rules.supply_rules_identity.0));
        }
        if self.buildings.len() <= index {
            self.buildings.resize_with(index + 1, || [None, None]);
        }
        let slots = &mut self.buildings[index];
        if slots[0]
            .as_ref()
            .is_some_and(|entry| entry.key.matches(building, supply_year, prices))
        {
            return Ok(slots[0].as_mut().expect("slot 0 matched"));
        }
        if slots[1]
            .as_ref()
            .is_some_and(|entry| entry.key.matches(building, supply_year, prices))
        {
            slots.swap(0, 1);
            return Ok(slots[0].as_mut().expect("slot 1 matched"));
        }
        let fresh = CachedBuilding {
            key: TargetsKey::from_building(building, supply_year, prices),
            targets: building_targets_for_building(
                rules,
                building,
                supply_year,
                prices,
                missing_entry,
            )?,
            plan: None,
            materials: None,
            supplies: None,
            without_keeping: WithoutKeeping::NotReckoned,
        };
        slots[1] = slots[0].take();
        slots[0] = Some(fresh);
        #[cfg(test)]
        {
            self.target_computations += 1;
        }
        Ok(slots[0].as_mut().expect("entry installed above"))
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
fn building_targets(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
    missing_entry: &str,
) -> Result<BuildingTargets, DataError> {
    let building = &place.buildings[index];
    building_targets_for_building(rules, building, place.supply_year, prices, missing_entry)
}

fn building_targets_for_building(
    rules: &Rules,
    building: &crate::BuildingState,
    supply_year: u16,
    prices: &[u64],
    missing_entry: &str,
) -> Result<BuildingTargets, DataError> {
    let definition = definition_of(rules, building, missing_entry)?;
    targets_by(rules, supply_year, building, definition, prices)
}

fn definition_of<'a>(
    rules: &'a Rules,
    building: &crate::BuildingState,
    missing_entry: &str,
) -> Result<&'a crate::BuildingType, DataError> {
    rules
        .building_def(&building.kind)
        .ok_or_else(|| missing_data(missing_entry.into(), "unknown building"))
}

fn targets_by(
    rules: &Rules,
    supply_year: u16,
    building: &crate::BuildingState,
    definition: &crate::BuildingType,
    prices: &[u64],
) -> Result<BuildingTargets, DataError> {
    let (mut purposes, upkeep) =
        annual_targets_parts(rules, definition, building, supply_year, prices)?;
    let recipe_count = purposes.len();
    purposes.extend(upkeep);
    purposes.extend(boat_purposes(rules, building)?);
    Ok(BuildingTargets {
        purposes,
        groups: group::groups(rules, definition, building, supply_year, prices)?,
        recipe_count,
    })
}

impl BuildingTargets {
    fn plan(
        &self,
        rules: &Rules,
        building: &crate::BuildingState,
        prices: &[u64],
    ) -> Result<StockPlan, DataError> {
        grouped_plan(
            rules,
            building,
            prices,
            &self.purposes,
            &self.groups,
            self.recipe_count,
        )
    }

    /// The plan of the recipes alone. They are planned first, so they get here what they get of the whole plan.
    fn plan_recipes(
        &self,
        rules: &Rules,
        building: &crate::BuildingState,
        prices: &[u64],
    ) -> Result<StockPlan, DataError> {
        grouped_plan(
            rules,
            building,
            prices,
            &self.purposes[..self.recipe_count],
            &self.groups,
            self.recipe_count,
        )
    }

    fn materials(&self, rules: &Rules, prices: &[u64]) -> Result<BTreeSet<usize>, DataError> {
        reserve::materials(rules, prices, &self.purposes[..self.recipe_count])
    }

    fn supplies(&self, rules: &Rules, prices: &[u64]) -> Result<BTreeSet<usize>, DataError> {
        let mut supplies = self.materials(rules, prices)?;
        // The only containers a building's purposes ask for are its recipes'.
        for purpose in &self.purposes {
            if reserve::is_container(&purpose.input) {
                let members = group::members(rules, prices, &purpose.input)?;
                supplies.extend(members.into_iter().map(|(good, _)| good));
            }
        }
        Ok(supplies)
    }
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
    /// A building upkeep or repair class with building-only supply values.
    BuildingClass(String),
}

impl Input {
    /// Whether nothing but fresh food serves this input: a good that is fresh food, or a class of which every member is.
    pub(crate) fn is_fresh_food(&self, rules: &Rules) -> bool {
        match self {
            Self::Good(index) => rules.goods.get(*index).is_some_and(is_fresh),
            Self::Class { id, .. } => {
                let mut members = rules
                    .goods
                    .iter()
                    .filter(|good| good.category_supplied(id, 1) > 0)
                    .peekable();
                members.peek().is_some() && members.all(is_fresh)
            }
            Self::BuildingClass(_) => false,
        }
    }
}

/// An annual target in the input's own units.
#[derive(Clone, Debug)]
pub struct Purpose {
    /// The good or class the purpose consumes.
    pub input: Input,
    /// Target at full staffing.
    pub target: ExactRatio,
    /// Exact daily need when the purpose is finite rather than annual.
    pub daily_use: Option<ExactRatio>,
    /// Whole-good equivalents already backed by a repair reservation.
    pub backed: BTreeMap<usize, ExactRatio>,
    /// The goods that a recipe makes with it, by-products too. Empty for upkeep, tools and gear.
    pub makes: Vec<usize>,
}

/// Whole goods and opened pantry balances assigned to one purpose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// Whole units assigned, indexed by good.
    pub stock: Vec<u64>,
    /// Open pantry balances assigned, indexed by good.
    pub pantry: Vec<ExactRatio>,
    /// Unfilled target, in the purpose's own units.
    pub shortfall: ExactRatio,
}

/// What a purpose still needs of a class that the data mark with `alternatives` (CK-802), or a method of one of the materials that its
/// recipes share its work between (CK-813).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// What the building lacks, in the class's own units or in days of work.
    pub need: ExactRatio,
    /// The goods that serve, the one to ask for first at the front.
    pub members: Vec<Alternative>,
}

/// A good that may fill a [`Choice`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alternative {
    /// The good's index.
    pub good: usize,
    /// What a unit of it supplies, in the unit of the need.
    pub supply: ExactRatio,
    /// How many of the good's units in the plan's wants are for this need.
    pub wanted: u64,
    /// The goods that the work makes with it, by-products too.
    pub makes: Vec<usize>,
}

/// Units of a good that a plan orders for one input of a recipe (CK-789).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeLot {
    /// The good's index.
    pub good: usize,
    /// The units ordered.
    pub units: u64,
    /// The goods that the recipe makes, by-products too.
    pub makes: Vec<usize>,
}

/// Building stock reserved for annual purposes and the remaining whole-unit wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockPlan {
    /// Whole physical stock unavailable for outside draws or sale.
    pub protected: Vec<u64>,
    /// Whole units wanted by good, summed across purposes.
    pub wants: Vec<u64>,
    /// What is still needed where any of several goods may fill it. The wants have it as the first of them.
    pub choices: Vec<Choice>,
    /// The part of the wants that recipes order, apart from the choices.
    pub lots: Vec<RecipeLot>,
}

mod allocation;
mod fill;
pub(crate) mod planning;
pub(crate) mod recipe_month;
pub(crate) mod reserve;
pub(crate) mod targets;
mod walk;

use planning::building_members;
pub(crate) use planning::credit_repair_reserve;
use planning::grouped_plan;
use planning::order_lots;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use planning::plan_order_view_with_reserve;
pub use planning::plan_stock;
use planning::repair_daily_use;
#[cfg(test)]
pub(crate) use planning::repairs_first;
use planning::units_alone;

pub(crate) use walk::Claims;
pub use walk::Walked;
pub(crate) use walk::claimed_stock;
pub use walk::walk_purposes;

pub use targets::annual_targets;
use targets::annual_targets_parts;
use targets::annual_work_tools;
use targets::boat_purposes;
pub(crate) use targets::monthly_batches;

pub use fill::{Filled, fill};

pub use allocation::assign;
pub use allocation::choose_payer;
pub use allocation::forecast_draw;
pub use allocation::order;
pub use allocation::target_cap;
pub(crate) use allocation::target_cap_bounded;

/// What a building sets aside and wants to buy, before anyone's budget or its own room limits it, or nothing for one that does not
/// stand.
/// The building's `view` is left as the stock those wants were planned from.
///
/// # Errors
/// Returns an error for a building or a stock that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn building_plan(
    rules: &Rules,
    place: &crate::PlaceState,
    view: &mut crate::PlaceState,
    index: usize,
    prices: &[u64],
) -> Result<Option<StockPlan>, DataError> {
    let building = &place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("supply.orders".into(), "unknown building"))?;
    if crate::building_condition::standing_units(definition, building)
        .map_err(|problem| missing_data("supply.orders".into(), problem))?
        == 0
    {
        return Ok(None);
    }
    if let Some(communal) = view.buildings[index]
        .storehouse_accounts
        .as_ref()
        .map(|accounts| accounts.communal.clone())
    {
        view.buildings[index].stock = communal;
    }
    credit_repair_reserve(rules, &mut view.buildings[index], building)?;
    let plan = if building
        .condition
        .repair_reserve
        .contains_key(&crate::building_condition::RepairSource::Building)
    {
        plan_order_view_with_reserve(
            rules,
            &view.buildings[index],
            building,
            view.supply_year,
            prices,
        )?
    } else {
        cached_plan(rules, view, index, prices, "supply.orders")?
    };
    Ok(Some(plan))
}

#[cfg(any(test, feature = "test-fixtures"))]
#[cfg_attr(
    all(not(test), feature = "test-fixtures"),
    expect(
        clippy::wildcard_imports,
        reason = "test-fixture module shared with integration tests"
    )
)]
mod tests;

/// Shared supply fixture for daily price and owner-draw tests.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub(crate) fn survival_draw_fixture() -> (Rules, crate::PlaceState, usize, usize) {
    tests::support::survival_draw_fixture()
}
