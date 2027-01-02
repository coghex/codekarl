//! Authored goods, population types and household rule defaults.

use super::{BTreeMap, Deserialize};

const fn default_goods_learn_pm() -> u16 {
    50
}

pub(super) const fn default_status_points() -> u16 {
    30
}

pub(super) const fn default_security_points() -> u16 {
    30
}

pub(super) const fn default_near_pm() -> u16 {
    125
}

pub(super) const fn default_clothing_near_pm() -> u16 {
    83
}

pub(super) const fn default_hire_pm() -> u16 {
    100
}

pub(super) const fn default_activity() -> u16 {
    2
}

pub(super) const fn default_leave_pm() -> u16 {
    50
}

/// A good and its integer simulation units.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Good {
    /// Display category; functional groups use tags instead.
    #[serde(default)]
    pub category: String,
    /// Learning threshold in per-mille of the culture's population.
    #[serde(default = "default_goods_learn_pm")]
    pub learn_pm: u16,
    /// Stable lower-case key.
    pub id: String,
    /// Daily fraction of stock that spoils, in millionths.
    #[serde(default)]
    pub spoil_ppm: u32,
    /// Daily fraction lost of what stands stacked at its maker, above the limit of its store, in millionths (CK-686).
    ///
    /// A good with this number stays with its maker when nobody has room for it.
    #[serde(default)]
    pub stack_spoil_ppm: Option<u32>,
    /// Open-vocabulary category keys shared by presentation and category queries.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Category units supplied per unit of this good, in thousandths.
    #[serde(default)]
    pub supplies: BTreeMap<String, u64>,
    /// Human-readable unit.
    pub unit: String,
    /// Weight in grams per unit.
    pub weight_g: u64,
    /// Cargo volume in millilitres per unit (zero for live herds).
    pub volume_ml: u64,
    /// Excluded from indoor storage volume, while retaining its cargo volume.
    #[serde(default)]
    pub stacked_outside: bool,
    /// Clothing person-days supplied by one whole unit.
    #[serde(default)]
    pub clothing_person_days: u64,
    /// Energy in kilocalories per unit as it is eaten at an ordinary meal. Nothing where the good must be milled first.
    #[serde(default)]
    pub kcal: u64,
    /// The mark of grain for people that must be milled before it is a meal (CK-894): its energy in kilocalories per unit, named here in
    /// place of `kcal`. So everything that asks for the food of a meal finds none in it, and only what means the grain itself asks for
    /// [`Good::food_value`]. Its other nutrients stand as they are in the grain.
    #[serde(default)]
    pub unmilled_kcal: u64,
    /// Protein in grams per unit.
    #[serde(default)]
    pub protein_g: u64,
    /// Vitamin C in milligrams per unit.
    #[serde(default)]
    pub vitamin_c_mg: u64,
    /// Vitamin A in micrograms per unit.
    #[serde(default)]
    pub vitamin_a_ug: u64,
    /// Iron in milligrams per unit.
    #[serde(default)]
    pub iron_mg: u64,
    /// Iodine in micrograms per unit.
    #[serde(default)]
    pub iodine_ug: u64,
    /// Vitamin D in micrograms per unit.
    #[serde(default)]
    pub vitamin_d_ug: u64,
    /// Calcium in milligrams per unit.
    #[serde(default)]
    pub calcium_mg: u64,
    /// Legacy value used only by tests awaiting kcal migration.
    #[cfg(any(test, feature = "legacy-hunger"))]
    #[serde(skip)]
    pub hunger_centi: u32,
    /// Needs value in hundredths of a person-day per unit for non-food goods.
    #[serde(default)]
    pub necessities_centi: u32,
    /// Niceties value in hundredths of a person-day per unit.
    pub niceties_centi: u32,
    /// Luxuries value in hundredths of a person-day per unit.
    pub luxuries_centi: u32,
    /// Base value in whole notional value units.
    pub base_price: u64,
    /// Per-person storage cap in thousandths of a good unit.
    pub pop_limit_milli: u64,
}

impl Good {
    /// Whole units of this good needed for a category amount, if it belongs to it.
    #[must_use]
    pub fn units_for_category(&self, category: &str, amount: u64) -> Option<u128> {
        if !self.tags.iter().any(|tag| tag == category) {
            return None;
        }
        let supply = u128::from(*self.supplies.get(category).unwrap_or(&1000));
        if supply == 0 {
            return None;
        }
        Some((u128::from(amount) * 1000).div_ceil(supply))
    }

    /// Thousandths of `category` that `units` of this good supply, if it belongs to it.
    #[must_use]
    pub fn category_supplied(&self, category: &str, units: u128) -> u128 {
        if units == 0 || !self.tags.iter().any(|tag| tag == category) {
            return 0;
        }
        if self.supplies.is_empty() {
            return units.saturating_mul(1000);
        }
        units.saturating_mul(u128::from(*self.supplies.get(category).unwrap_or(&1000)))
    }
}

/// What the data say of a class of goods as a whole.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GoodsClass {
    /// A building that works with the class has room for each member alone, and at the market it orders a dearer member for what the
    /// cheaper ones on offer do not cover (CK-802). Other classes are ordered as their cheapest member.
    #[serde(default)]
    pub alternatives: bool,
}

/// A population type's startup and employment rules.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PopType {
    /// Stable lower-case key.
    pub id: String,
    /// Inclusive opening credit bounds in whole per-mille; required for every pop type.
    #[serde(default)]
    pub opening_credit_pm: Option<[u16; 2]>,
    /// Dependents per 1000 people.
    pub dependent_pm: u16,
    /// Share of a household's necessities cost accepted as a minimum wage, in per-mille.
    #[serde(default)]
    pub min_wage_pm: u16,
    /// Births per 1000 workers per year.
    #[serde(skip)]
    pub births_pm_year: u16,
    /// Deaths per 1000 workers per year.
    #[serde(skip)]
    pub worker_deaths_pm_year: u16,
    /// Deaths per 1000 dependents per year.
    #[serde(skip)]
    pub dependent_deaths_pm_year: u16,
    /// Necessities expectation in ‰.
    pub necessities_expectation_pm: u16,
    /// Niceties expectation in ‰.
    pub niceties_expectation_pm: u16,
    /// Luxuries expectation in ‰.
    pub luxuries_expectation_pm: u16,
    /// Fuel each person needs a day, in thousandths of a fuel unit; nothing until data names it.
    #[serde(default)]
    pub fuel_need_milli_day: u64,
    /// Heating fuel in millionths per person per degree-day below the base.
    #[serde(default)]
    pub fuel_heat_micro_per_degree_day: u64,
    /// Niceties earned by burning the full comfort allowance, per mille.
    #[serde(default)]
    pub fuel_comfort_niceties_pm: u16,
    /// Security buff from the pop type's own armed following (e.g. retinue), in per-mille.
    #[serde(default)]
    pub security_retinue_pm: u16,
}

/// A pair of per-mille values indexed by sex.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SexShares {
    /// Share for women.
    pub women: u16,
    /// Share for men.
    pub men: u16,
}

/// The opening need that food methods serve.
pub const FOOD_NEED: &str = "food";

/// The opening need that fuel methods serve.
pub const FUEL_NEED: &str = "fuel";

impl Good {
    /// Whether it is grain for people that must be milled before it is a meal.
    #[must_use]
    pub const fn is_unmilled(&self) -> bool {
        self.unmilled_kcal > 0
    }

    /// The kcal that a unit holds, whether or not it can be eaten at an ordinary meal. One of the two is always nothing.
    #[must_use]
    #[inline]
    pub const fn food_value(&self) -> u64 {
        if self.is_unmilled() {
            self.unmilled_kcal
        } else {
            self.kcal
        }
    }

    /// The kcal that ordinary meals may count of what is opened of it: nothing of a grain that must be milled. What a last resort leaves of a
    /// bushel lies in the same pantry, but only the next last resort may eat it (CK-895).
    #[must_use]
    pub const fn ready_part(&self, opened: u64) -> u64 {
        if self.is_unmilled() { 0 } else { opened }
    }
}
