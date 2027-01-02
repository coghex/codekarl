//! What `ck-economy-hiring` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::counter_records::add_counter_units;
pub use crate::housing_fill::give;
pub use crate::local_employment::fill_monthly_hiring;
pub use crate::local_employment::hiring_cap;
pub use crate::movement_assets::end_worked_days;
pub use crate::movement_assets::transfer_movement_assets;
pub use crate::overflow_settlement::settle_overflow;
pub use crate::ownership_shares::ForgottenOwner;
pub use crate::ownership_shares::building_owners;
pub use crate::ownership_shares::owner_pop_kind;
pub use crate::ownership_shares::resolve_emptied_pop;
pub use crate::ownership_shares::resolve_owner_shares_for;
pub use crate::ownership_shares::resolve_place_ownership;
pub use crate::ownership_shares::storage_keeper_pool;
pub use crate::population_moves::ensure_pop_with_estates;
pub use crate::recruitment::accrue_leave;
pub use crate::recruitment::source_order;
pub use crate::rent_collection::collect_monthly_rent_traced;
pub use crate::rules_data::missing_data;
pub use crate::satisfaction::drift_value;
pub use crate::satisfaction::satisfaction_adjusted;
pub use crate::staffed_production::BorrowedJobPool;
pub use crate::staffed_production::borrowed_building_job_pools_into;
pub use crate::staffed_production::standing_job_pools;
pub use crate::stock_ledger::reconcile_intervening_stock;
pub use crate::stock_ledger::total_herds;
pub use crate::stock_ledger::total_stored_goods;
pub use crate::storehouse_payments::charge_storehouse_fees_traced;

/// The condition of buildings.
pub mod building_condition {
    /// Change a condition by one month. Returns whether a collapse is due.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn apply_month(
        condition: &mut crate::building_condition::StructuralCondition,
        unmet: &ck_sim::exact_ratio::ExactRatio,
        iron: &ck_sim::exact_ratio::ExactRatio,
        makeshift: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<bool, &'static str> {
        crate::building_condition::apply_month(condition, unmet, iron, makeshift)
    }

    /// Carry out the repair that a building has planned for the month. Returns the whole units opened, by good.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn commit_repair_building(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        book: &crate::contracts::ContractBook,
        building_index: usize,
    ) -> Result<Vec<u64>, crate::DataError> {
        crate::building_condition::commit_repair_building(rules, place, book, building_index)
    }

    pub use crate::building_condition::{
        StructuralUpkeepOutcome, decay_ruins, has_filled_producer, plan_repair_from_classes,
        prepare_collapse_geometry, prepare_downsize_geometry, prepare_place_structural_upkeep,
        refresh_repair_intent, remaining_repair_materials, ruin_has_away_reference, standing_units,
    };
    pub use crate::contract_data::locks::apply_estate_capture;
}

/// Cold.
pub mod cold {
    /// The deaths to expect of the cold, in millionths, for a pressure that has been checked.
    #[inline]
    #[must_use]
    pub fn expected_deaths_millionths_validated(
        rules: &crate::cold::ColdRules,
        people: u64,
        stage: crate::population::Stage,
        pressure: &ck_sim::exact_ratio::ExactRatio,
        clothing_pm: u16,
    ) -> Option<ck_sim::exact_ratio::ExactRatio> {
        crate::cold::expected_deaths_millionths_validated(
            rules,
            people,
            stage,
            pressure,
            clothing_pm,
        )
    }

    pub use crate::cold::{ColdState, expected_deaths};
}

/// The contracts as they are saved.
pub mod contract_data {
    pub use crate::contract_data::LabourShift;

    /// The book of contracts.
    pub mod book {
        pub use crate::contract_data::book::ContractBook;
    }
}

/// The risks of death.
pub mod death_risks {
    pub use crate::death_risks::{
        PopEligibilityPlan, RulesEligibilityTable, eligible_counts, fail, plan,
    };
}

/// Deaths.
pub mod deaths {
    pub use crate::deaths::{DayPlan, DeathPlans, Ledger, StandingWorkTotals, WorkRiskIndex};
}

/// What people have eaten, by row.
pub mod diet_rows {
    /// Disable those whom their diet disables today. On an error the place may be partly changed. Returns their jobs, which the caller settles.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn disability_day_in_place(
        rules: &crate::Rules,
        next: &mut crate::PlaceState,
        named: &[crate::population::Population],
    ) -> Result<crate::lost_jobs::LostJobs, crate::DataError> {
        crate::diet_rows::disability_day_in_place(rules, next, named)
    }
}

/// The state of a place.
pub mod economy_state {
    pub use crate::economy_state::set_clock;
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::renew;

    /// The days of alms.
    pub mod alms {
        pub use crate::food_plan::alms::alms_day_of;
    }
}

/// Forecasts.
pub mod forecast {

    /// The forecast of a month.
    pub mod monthly_forecasts {
        pub use crate::forecast::monthly_forecasts::monthly_level_profit;
    }
}

/// Fuel.
pub mod fuel {
    pub use crate::fuel::initial_cold_coverage;

    /// The fuel that homes leave to work.
    pub mod after_homes {
        pub use crate::fuel::after_homes::{set_weighed, weighed};
        pub use crate::ledger_ops::works_on_spare;
    }
}

/// What the last person of a pop leaves.
pub mod last_person_assets {
    pub use crate::last_person_assets::pass_on_after_move;
}

/// Who works where in a place.
pub mod local_employment {
    pub use crate::local_employment::{Idle, most_idle};
}

/// Jobs lost with a building.
pub mod lost_jobs {
    pub use crate::lost_jobs::LostJobs;
    pub use crate::state_records::work::occupied;
}

/// Night soil.
pub mod night_soil {
    pub use crate::ledger_ops::night_soil::arrive;
    pub use crate::night_soil::Brought;
}

/// The ageing of homes.
pub mod place_ageing {
    /// The jobs of a pop's women and men with those who hold them, or `None` for an inconsistent place.
    #[inline]
    #[must_use]
    pub fn rosters(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Option<[Vec<crate::population::EmploymentJob>; 2]> {
        crate::place_ageing::rosters(rules, place, pop)
    }

    /// Age the people of a place. On an error the place may be partly changed. Returns the jobs that somebody aged out of, which the caller settles.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn advance_in_place(
        rules: &crate::Rules,
        next: &mut crate::PlaceState,
        named: &[crate::population::Population],
    ) -> Result<crate::lost_jobs::LostJobs, crate::DataError> {
        crate::place_ageing::advance_in_place(rules, next, named)
    }

    pub use crate::place_ageing::home_workforce;
}

/// Sickness in a place.
pub mod place_disease {
    /// Take a day of disease in all places. On an error the economy may be partly changed. Returns the plans of each place, and the jobs of those who die or are disabled.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn apply_world_in_transaction(
        rules: &crate::Rules,
        economy: &mut crate::EconomyState,
        inputs: &WorldInputs<'_>,
    ) -> Result<
        std::collections::BTreeMap<
            String,
            (
                Vec<crate::place_disease::CellPlan>,
                crate::lost_jobs::LostJobs,
            ),
        >,
        crate::DataError,
    > {
        crate::place_disease::apply_world_in_transaction(rules, economy, inputs)
    }

    pub use crate::place_disease::WorldInputs;
}

/// Recipes.
pub mod recipe {
    pub use crate::recipe::monthly_projection::monthly_recipe_values;
}

/// The staffing of job pools.
pub mod staffed_production {
    pub use crate::staffed_production::definition;
}

/// What a place had before a move.
pub mod staged_assets {
    /// Move what people take along from one pop to another. On an error the economy may be partly changed.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    #[inline]
    pub fn transfer_in_transaction(
        rules: &crate::Rules,
        economy: &mut crate::EconomyState,
        source: (usize, usize),
        destination: (usize, usize),
        snapshot: &mut Snapshot,
        people: u64,
    ) -> Result<Vec<u64>, crate::DataError> {
        crate::staged_assets::transfer_in_transaction(
            rules,
            economy,
            source,
            destination,
            snapshot,
            people,
        )
    }

    pub use crate::staged_assets::Snapshot;
}

/// The saved records of a place.
pub mod state_records {

    /// Deaths.
    pub mod deaths {
        pub use crate::state_records::deaths::{CausePool, LapsedWork, fail};
    }
}

/// Work to order.
pub mod to_order {
    pub use crate::to_order::{judging, judging_type};
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::{PlaceTrade, end_unstarted_jobs, held_job_counts};
}
