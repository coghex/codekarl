//! What the crates above this one need of its private parts. It is no interface for other callers, and `ck-economy-world` does not pass it
//! on.
//!
//! A module here has the name of the module whose items it opens.

/// The work that clients owe at harvest.
pub mod harvest_labour {
    pub use crate::harvest_labour::{
        is_harvest_labour_month, release_ended_contract_labour, release_finished_labour,
    };
}

/// The order of jobs by pay.
pub mod job_ranking {
    pub use crate::job_ranking::ranked_jobs;
    pub use crate::job_ranking::trim_and_rank_jobs_for_days;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::job_ranking::trim_jobs;
}

/// Births, ageing, sickness and death.
pub mod place_demography {
    pub use crate::place_demography::Inputs;

    /// Apply the noon transitions to a private copy, which the caller discards on an error.
    ///
    /// # Errors
    /// Returns an error for an inconsistent census, place or map input.
    #[inline]
    pub fn apply_in_transaction(
        rules: &crate::Rules,
        next: &mut crate::EconomyState,
        inputs: &Inputs<'_>,
    ) -> Result<(), crate::DataError> {
        crate::place_demography::apply_in_transaction(rules, next, inputs)
    }
}

/// The month of hiring and rent.
pub mod place_hiring {
    pub use crate::place_hiring::MonthlyInputs;
    pub use crate::place_hiring::monthly::monthly_phase_traced;
    pub use crate::place_hiring::monthly::{FillInputs, fill_places};
}

/// Levels and heads lost with a building.
pub mod structural_losses {
    pub use crate::structural_losses::{
        HerdSwitch, is_land, settle_lost_units, switching_heads_for, validate_carries_across_levels,
    };
}

/// Jobs that lost their worker.
pub mod vacated_jobs {
    pub use crate::vacated_jobs::Emptied;
    pub use crate::vacated_jobs::fill_emptied;
    pub use crate::vacated_jobs::{Day, fill_vacated_jobs};
}

/// Workers who lose or find a place.
pub mod worker_settlement {
    pub use crate::worker_settlement::settle_sex_jobs;
    pub use crate::worker_settlement::{ReturnsTogether, offer_each_return, offer_flagged_returns};
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod testing;
