//! What `ck-economy-consumption` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::live_caps::LiveCaps;
pub use crate::start_formulas::{fuel_credit, opening_output_for_records};
pub use ck_economy_herds_upkeep::internal::consumption::*;

/// The lamps of churches.
pub mod church_light {
    pub use crate::church_light::{burn, kept_by_building, kept_from_homes};
}

/// The workers present in the morning.
pub mod daily_production {
    pub use crate::daily_production::carry_and_day_yields::{
        CatchDay, RawYield, accrue_fraction, accrue_unpaid_daily, accrue_unpaid_daily_exact,
    };
    pub use crate::daily_production::raw_accrual_and_staffing::{
        CarryScale, accrue_raw_pooled, accrue_raw_pooled_exact, effective_manager_factor,
        herd_soft_limits, pooled_effective_days, production_days, production_days_exact,
        remaining_raw_work_share, save_shearing_work, within_the_boat,
    };
    pub use ck_economy::internal::consumption::daily_production::*;
}

/// Parts of `daily_recipe`.
pub mod daily_recipe {
    pub use crate::daily_recipe::{
        CuttingSpeeds, MilkLot, MorningPlan, SharedMorning, level_work, level_work_exact,
        plan_morning, recipe_credit_rates, record_full_condition_value_exact,
        round_container_needs, round_level_outputs, round_level_outputs_exact,
    };

    /// Share a morning's work between the stock recipes, milking and slaughter. A level cuts carcasses at its speed in `speeds`, so
    /// a cut takes more of its work when it is short of tools (CK-783).
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn allocate_shared_morning(
        rules: &crate::rules_data::Rules,
        definition: &ck_economy::BuildingType,
        building: &ck_economy::BuildingState,
        building_index: usize,
        prices: &[u64],
        date: ck_sim::Date,
        estate: &[crate::daily_production::HoldSplit],
        herd_locks: &crate::contracts::PlaceEstateLocks,
        limits: &[Option<u64>],
        level_work: &[Vec<(u32, crate::fractions::Fraction)>],
        status_place: Option<&mut ck_economy::PlaceState>,
        speeds: &CuttingSpeeds,
    ) -> Result<SharedMorning, crate::core_errors::DataError> {
        crate::daily_recipe::allocate_shared_morning(
            rules,
            definition,
            building,
            building_index,
            prices,
            date,
            estate,
            herd_locks,
            limits,
            level_work,
            status_place,
            speeds,
        )
    }

    /// The cutting that the levels can do in the work that they have left.
    #[inline]
    #[must_use]
    pub fn cutting_capacity(
        levels: &[(u32, crate::fractions::Fraction)],
        speeds: &CuttingSpeeds,
    ) -> crate::fractions::Fraction {
        crate::daily_recipe::cutting_capacity(levels, speeds)
    }

    /// Plan as [`plan_morning`] does, for a craft workshop whose store must also take the main goods already `planned` today,
    /// in thousandths by good (CK-657). With a `keeper` it is after supper: its keeping recipes alone are planned, as far as what they make finds
    /// room (CK-822).
    ///
    /// # Errors
    /// Returns an error for invalid state or a method mixing herd and stock recipes.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn plan_after(
        rules: &crate::rules_data::Rules,
        definition: &ck_economy::BuildingType,
        building: &ck_economy::BuildingState,
        prices: &[u64],
        month: u8,
        estate: &[crate::daily_production::HoldSplit],
        work_days: &[crate::fractions::Fraction],
        planned: &std::collections::BTreeMap<u32, u64>,
        keeper: Option<crate::daily_recipe::keeping::Keeper<'_>>,
    ) -> Result<MorningPlan, crate::core_errors::DataError> {
        crate::daily_recipe::plan_after(
            rules, definition, building, prices, month, estate, work_days, planned, keeper,
        )
    }

    /// Add full-condition recipe output at opening prices to this month's repair-value ring.
    #[inline]
    pub fn record_full_condition_value(
        rules: &crate::rules_data::Rules,
        prices: &[u64],
        building: &mut ck_economy::BuildingState,
        outputs: &std::collections::BTreeMap<
            u32,
            std::collections::BTreeMap<String, crate::fractions::Fraction>,
        >,
        factors_pm: &std::collections::BTreeMap<u32, u16>,
    ) -> Option<()> {
        crate::daily_recipe::record_full_condition_value(
            rules, prices, building, outputs, factors_pm,
        )
    }

    /// Parts of `daily_recipe::keeping`.
    pub mod keeping {
        pub use crate::daily_recipe::keeping::{EveningSalting, Hour, Keeper};
        pub use ck_economy::internal::consumption::daily_recipe::keeping::*;
    }
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {
    pub use ck_economy::internal::consumption::fuel::*;
    /// The fuel that homes can spare for work.
    pub mod after_homes {
        pub use crate::fuel::after_homes::answer;
        pub use ck_economy::internal::consumption::fuel::after_homes::*;
    }
}

/// The work of recipes.
pub mod recipe {
    pub use ck_economy::internal::consumption::recipe::*;
    /// Credits a building with what it made of a good, and carries the part of a unit.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn credit_output(
        rules: &crate::rules_data::Rules,
        building: &mut crate::building_records::BuildingState,
        output: &mut [u64],
        id: &str,
        milli: u64,
    ) -> Result<(), crate::core_errors::DataError> {
        crate::recipe::credit_output(rules, building, output, id, milli)
    }
}

/// The salting of meat and fish.
pub mod salting {
    pub use crate::salting::room;
    pub use ck_economy::internal::consumption::salting::*;
}

/// The calendar and the food of a year, as the start and the planner both reckon them.
pub mod start_formulas {
    pub use crate::start_formulas::{MONTH_DAYS, YEAR_DAYS, fresh_goods, from_herds, month_part};
    pub use ck_economy::internal::consumption::start_formulas::*;
}

/// What comes into stores.
pub mod stock_receipts {
    pub use crate::live_caps::storehouse_room;
    pub use ck_economy::internal::consumption::stock_receipts::*;
}

/// The room of stores.
pub mod storage_capacity {
    pub use crate::live_caps::LiveCaps;
}

/// The inputs of recipes.
pub mod supply {
    pub use crate::supply::{cached_plan_arc_for_building, fill, holds_lasting_food, recipe_food};
    pub use ck_economy::internal::consumption::supply::*;

    /// Shared reference to the cached planner result (zero-allocation hit path).
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn cached_plan_arc(
        rules: &crate::rules_data::Rules,
        place: &ck_economy::PlaceState,
        index: usize,
        prices: &[u64],
        missing_entry: &str,
    ) -> Result<
        std::sync::Arc<crate::state_records::supply::StockPlan>,
        crate::core_errors::DataError,
    > {
        crate::supply::cached_plan_arc(rules, place, index, prices, missing_entry)
    }

    /// The building's plan if its keeping recipes asked for nothing (CK-793), or none if its levels have no such recipe.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn plan_without_keeping(
        rules: &crate::rules_data::Rules,
        place: &ck_economy::PlaceState,
        building: &ck_economy::BuildingState,
        index: usize,
        prices: &[u64],
    ) -> Result<Option<crate::state_records::supply::StockPlan>, crate::core_errors::DataError>
    {
        crate::supply::plan_without_keeping(rules, place, building, index, prices)
    }

    /// What a workshop holds back.
    pub mod reserve {
        pub use crate::supply::reserve::workshop_month;
    }
}

/// Work to order.
pub mod to_order {
    pub use crate::to_order::room::{Promised, keep_what_fits, note_homes, promise, release};
    pub use crate::to_order::slow_by_condition;
    pub use ck_economy::internal::consumption::to_order::*;
}

/// The wages that buildings offer.
pub mod wage_offers {
    pub use crate::wage_offers::business_value_at;
}

/// The workers' part of a building's stock.
pub mod workers_part {
    pub use crate::workers_part::{
        Crew, PartDay, Theirs, grow_with, growth, open_at_work, raw_growth,
    };
}

/// The stores of workshops.
pub mod workshop_store {
    pub use crate::workshop_store::hold_room;
}
