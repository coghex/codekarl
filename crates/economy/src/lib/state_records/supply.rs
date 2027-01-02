//! What a place remembers of the materials that its buildings want in a year.

use crate::rules_data::RulesIdentityInner;
use crate::state_records::condition::{RepairIntent, RepairReserveLot, RepairSource};
use crate::state_records::herds::Conditions;
use crate::state_records::supply_groups::Group;
use crate::state_records::work::BoatWay;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::{BTreeMap, BTreeSet};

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
    /// The goods that a recipe makes with it, by-products too. Empty for upkeep, tools and gear.
    pub makes: Vec<usize>,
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

/// One direct or class input's exact normalized units per batch.
#[derive(Clone, Debug)]
pub struct Requirement {
    /// Good or class and its method-specific qualities.
    pub input: Input,
    /// Quantity of this input per batch.
    pub per_batch: ExactRatio,
}

/// Derived per-place memoization shared by the place's temporary stock views.
/// It is not encoded in saves, and does not participate in state equality.
#[derive(Clone, Debug, Default)]
pub struct Cache(pub std::sync::Arc<std::sync::Mutex<CacheState>>);

impl PartialEq for Cache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for Cache {}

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

/// What the supply cache of a place holds. It is never saved.
#[derive(Debug, Default)]
pub struct CacheState {
    /// The rules that the entries were made under. Other rules empty the cache.
    pub rules: Option<std::sync::Arc<RulesIdentityInner>>,
    /// Two-slot MRU per building so alternating `day_prices` and live `prices_milli`
    /// across noon, supper, views, and trader looks never thrash each other.
    pub buildings: Vec<[Option<CachedBuilding>; 2]>,
    /// Per-building memoization for year-768 base-price annual targets (`building_target_cap`).
    pub base_targets: Vec<Option<(TargetsKey, std::sync::Arc<Vec<Purpose>>)>>,
    /// Per-building memoization for `projected_milk_food` used by noon/supper views.
    pub milk_food: Vec<Option<(MilkFoodKey, u64)>>,
    /// Whether a test has switched the cache off.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub disabled: bool,
    /// How many times a test has seen targets computed.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub target_computations: usize,
    /// How many times a test has seen a plan computed.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub plan_computations: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MilkFoodStockKey {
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
pub(crate) struct MilkFoodLevelKey {
    method: u32,
    ground: Option<String>,
    boat: Option<u32>,
    paused: bool,
    ore_factor_pm: u16,
    weight_pm: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MilkFoodSpoiledInputs {
    spoiled_milli: BTreeMap<String, u64>,
    spoiled_fractions: BTreeMap<String, crate::RecipeFraction>,
}

/// What else the forecast reads where a milking method does other work too, so that the whole building is reckoned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MilkFoodOtherWork {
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
    pub(crate) fn from_building(building: &crate::BuildingState) -> Self {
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

    pub(crate) fn matches(&self, building: &crate::BuildingState) -> bool {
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

/// Everything that the food expected from a building's milk depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MilkFoodKey {
    year: u16,
    month: u8,
    kind: String,
    form: crate::BuildingForm,
    units: u32,
    levels: u32,
    method_levels: Vec<u32>,
    level_records: Vec<MilkFoodLevelKey>,
    herds: Vec<u64>,
    conditions: Conditions,
    culture: Option<String>,
    /// None where the milk stands alone (`recipe::milk_stands_alone`).
    other_work: Option<MilkFoodOtherWork>,
    stock_key: MilkFoodStockKey,
}

impl MilkFoodKey {
    /// The key of a building as it stands. Where the milk uses no stock of the building, `added_stock` is the most that its stock may be added to.
    #[must_use]
    pub fn from_building(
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

    /// Whether the building still gives the same answer in this month.
    #[must_use]
    #[inline]
    pub fn matches(&self, building: &crate::BuildingState, year: u16, month: u8) -> bool {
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

/// Everything that the yearly purposes of a building depend on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetsKey {
    kind: String,
    form: crate::BuildingForm,
    units: u32,
    storage_levels: u32,
    levels: Vec<u32>,
    /// Each level's distance factor and its weight (CK-740).
    ore_factors: Vec<(u16, u16)>,
    /// Each level's boat and its way (CK-741).
    boats: Vec<Option<(u32, Option<BoatWay>)>>,
    year: u16,
    prices: Vec<u64>,
    condition_value: u32,
    recovery_carry: ExactRatio,
    repair_intent: Option<RepairIntent>,
}

/// The stores that a plan was made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanKey {
    stock: Vec<u64>,
    pantry: BTreeMap<String, u64>,
    fractions: BTreeMap<String, crate::RecipeFraction>,
    repair_reserve: BTreeMap<RepairSource, BTreeMap<u32, RepairReserveLot>>,
}

/// What is kept of one building at one set of prices.
#[derive(Debug)]
pub struct CachedBuilding {
    /// What the purposes were made from.
    pub key: TargetsKey,
    /// Its purposes.
    pub targets: BuildingTargets,
    /// Its last plan and the stores that the plan was made from.
    pub plan: Option<(PlanKey, std::sync::Arc<StockPlan>)>,
    /// Made when a workshop is first asked for them.
    pub materials: Option<std::sync::Arc<BTreeSet<usize>>>,
    /// Those and the containers of the recipes, made when an owner first supplies the building.
    pub supplies: Option<std::sync::Arc<BTreeSet<usize>>>,
    /// The purposes without those of the keeping recipes, made at the first meal.
    pub without_keeping: WithoutKeeping,
}

/// The purposes of a building without those of its keeping recipes.
#[derive(Debug)]
pub enum WithoutKeeping {
    /// Nobody has asked for them yet.
    NotReckoned,
    /// No level of the building has a keeping recipe.
    NoKeeper,
    /// The purposes that are left.
    Targets(BuildingTargets),
}

pub(crate) fn boat_key(level: &crate::LevelRecord) -> Option<(u32, Option<BoatWay>)> {
    level.boat.map(|kind| (kind, level.boat_wear.way))
}

impl TargetsKey {
    /// Whether the building still has the same purposes in this year at these prices.
    #[must_use]
    #[inline]
    pub fn matches(&self, building: &crate::BuildingState, year: u16, prices: &[u64]) -> bool {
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

    /// The key of a building as it stands.
    pub fn from_building(building: &crate::BuildingState, year: u16, prices: &[u64]) -> Self {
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
    /// Whether the stores of the building are still the same.
    #[must_use]
    #[inline]
    pub fn matches(&self, building: &crate::BuildingState) -> bool {
        self.stock == building.stock
            && self.pantry == building.recipe_state.pantry_milli
            && self.fractions == building.recipe_state.pantry_fractions
            && self.repair_reserve == building.condition.repair_reserve
    }

    /// The stores of a building as they stand.
    #[must_use]
    pub fn from_building(building: &crate::BuildingState) -> Self {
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
pub struct BuildingTargets {
    /// What the building needs goods for.
    pub purposes: Vec<Purpose>,
    /// The purposes that the same goods can serve, together.
    pub groups: Vec<Group>,
    /// How many of the purposes, from the first, are of recipes.
    pub recipe_count: usize,
}
