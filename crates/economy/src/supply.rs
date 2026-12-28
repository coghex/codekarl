//! Ordered annual assignment of building stock to input purposes.

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::exact_ratio::ExactRatio;

use num_bigint::BigInt;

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
    /// Two-slot MRU per building so alternating `day_prices` and live `prices_milli`
    /// across noon, supper, views, and trader looks never thrash each other.
    buildings: Vec<[Option<CachedBuilding>; 2]>,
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
pub(crate) fn cached_plan(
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
    let building = &place.buildings[index];
    let mut cache = place
        .supply_cache
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(test)]
    if cache.disabled {
        let cold = building_targets(rules, place, index, prices, missing_entry)?;
        return cold.plan(rules, building, prices).map(std::sync::Arc::new);
    }
    let entry = cache.building(rules, place, index, prices, missing_entry)?;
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
pub(crate) fn workshop_materials(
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
    #[cfg(test)]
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
pub(crate) fn recipe_supplies(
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
    #[cfg(test)]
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
        let building = &place.buildings[index];
        if self.rules.as_ref().is_none_or(|previous| {
            !std::sync::Arc::ptr_eq(previous, &rules.supply_rules_identity.0)
        }) {
            self.buildings.clear();
            self.rules = Some(std::sync::Arc::clone(&rules.supply_rules_identity.0));
        }
        if self.buildings.len() <= index {
            self.buildings.resize_with(index + 1, || [None, None]);
        }
        let slots = &mut self.buildings[index];
        if slots[0]
            .as_ref()
            .is_some_and(|entry| entry.key.matches(building, place.supply_year, prices))
        {
            return Ok(slots[0].as_mut().expect("slot 0 matched"));
        }
        if slots[1]
            .as_ref()
            .is_some_and(|entry| entry.key.matches(building, place.supply_year, prices))
        {
            slots.swap(0, 1);
            return Ok(slots[0].as_mut().expect("slot 1 matched"));
        }
        let fresh = CachedBuilding {
            key: TargetsKey::from_building(building, place.supply_year, prices),
            targets: building_targets(rules, place, index, prices, missing_entry)?,
            plan: None,
            materials: None,
            supplies: None,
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

fn building_targets(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
    missing_entry: &str,
) -> Result<BuildingTargets, DataError> {
    let building = &place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data(missing_entry.into(), "unknown building"))?;
    let (mut purposes, upkeep) =
        annual_targets_parts(rules, definition, building, place.supply_year, prices)?;
    let recipe_count = purposes.len();
    purposes.extend(upkeep);
    purposes.extend(boat_purposes(rules, building)?);
    Ok(BuildingTargets {
        purposes,
        groups: group::groups(rules, definition, building, place.supply_year, prices)?,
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

/// Building stock reserved for annual purposes and the remaining whole-unit wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockPlan {
    /// Whole physical stock unavailable for outside draws or sale.
    pub protected: Vec<u64>,
    /// Whole units wanted by good, summed across purposes.
    pub wants: Vec<u64>,
}

mod allocation;
mod planning;
pub(crate) mod recipe_month;
pub(crate) mod reserve;
mod targets;
mod walk;

use planning::building_members;
pub(crate) use planning::credit_repair_reserve;
use planning::grouped_plan;
use planning::order_lots;
pub(crate) use planning::plan_order_view_with_reserve;
pub use planning::plan_stock;
use planning::repair_daily_use;
pub(crate) use planning::repairs_first;

pub(crate) use walk::{Walked, walk_purposes};

pub use targets::annual_targets;
use targets::annual_targets_parts;
use targets::boat_purposes;

pub use allocation::assign;
pub use allocation::choose_payer;
pub use allocation::forecast_draw;
pub use allocation::order;
pub use allocation::target_cap;
pub(crate) use allocation::target_cap_bounded;

#[cfg(test)]
mod tests;
