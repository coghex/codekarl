//! Ordered annual assignment of building stock to input purposes.

use std::collections::BTreeMap;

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
    form: crate::BuildingForm,
    units: u32,
    storage_levels: u32,
    levels: Vec<u32>,
    ore_factors: Vec<u16>,
    year: u16,
    prices: Vec<u64>,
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
    targets: Vec<Purpose>,
    groups: Vec<group::Group>,
    recipe_count: usize,
    plan: Option<(PlanKey, StockPlan)>,
}

/// Look up the same planner result for the exact building view at this read.
#[expect(
    clippy::too_many_lines,
    reason = "The cached plan keeps keying and invalidation together with its cold path."
)]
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
            .map(|level| level.ore_factor_pm)
            .collect(),
        year: place.supply_year,
        prices: prices.to_vec(),
        repair_intent: building.condition.repair_intent.clone(),
    };
    let view = PlanKey {
        stock: building.stock.clone(),
        pantry: building.recipe_state.pantry_milli.clone(),
        fractions: building.recipe_state.pantry_fractions.clone(),
        repair_reserve: building.condition.repair_reserve.clone(),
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

pub(crate) use walk::walk_purposes;

pub use targets::annual_targets;
use targets::annual_targets_parts;

pub use allocation::assign;
pub use allocation::choose_payer;
pub use allocation::forecast_draw;
pub use allocation::order;
pub use allocation::target_cap;
pub(crate) use allocation::target_cap_bounded;

#[cfg(test)]
mod tests;
