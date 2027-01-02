//! What the whole day in `ck-economy-world` needs of the private parts of this crate.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::culture_targets::credit_culture_use;
pub use crate::meal_energy::{consume_pop_energy, finish_pop_energy_meal};
pub use crate::owner_turn::OwnerTurn;

/// Labour owed to lords.
pub mod clientship {
    pub use crate::clientship::hospitality::feed_hospitality_lord;
    pub use crate::clientship::hospitality::{hospitality_clients, is_hospitality_day};
}

/// The clothes of homes.
pub mod clothing {

    /// Wears the clothes of a home for a day.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn consume_with_locks(
        rules: &crate::Rules,
        pop: &mut crate::PopState,
        pop_index: usize,
        prices: &[u64],
        ledger: &mut crate::DailyConsumptionLedger,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<(), crate::DataError> {
        crate::clothing::consume_with_locks(rules, pop, pop_index, prices, ledger, locks)
    }

    /// Fetches the clothes that a home lacks from the stores of its owners.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn draw_with_locks(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop_index: usize,
        prices: &[u64],
        owners: &[Vec<u64>],
        allowances: &mut [Vec<u64>],
        locks: &crate::contracts::PlaceEstateLocks,
        turn: &mut crate::OwnerTurn<'_>,
    ) -> Result<(), crate::DataError> {
        crate::clothing::draw_with_locks(
            rules, place, pop_index, prices, owners, allowances, locks, turn,
        )
    }
}

/// The comforts that a class of goods may fill.
pub mod comfort_groups {
    pub use crate::comfort_groups::draw_with_locks;
}

/// Goods that find no room, sent on by the alms of the day.
pub mod dated_alms {
    pub use crate::dated_alms::settle_day;
}

/// The supper of a place.
pub mod evening_meal {
    pub use crate::evening_meal::{FirstRows, Moves, serve};
}

/// The arithmetic of meals.
pub mod food_energy {
    pub use crate::food_energy::MealPlaceCache;
    pub use crate::food_energy::meals_and_nutrients::{
        apply_noon_meal_health, record_childhood_meal,
    };

    /// What a home does when it has nothing else to eat.
    pub mod last_resort {
        pub use crate::food_energy::last_resort::GrainRights;
    }

    /// The foods of a meal.
    pub mod plate {
        pub use crate::food_energy::plate::Foods;
    }

    /// A home's supper in play.
    pub mod supper {
        pub use crate::food_energy::supper::Table;
    }
}

/// The food plans of homes.
pub mod food_plan {

    /// The days of alms.
    pub mod alms {
        pub use crate::food_plan::alms::alms_day_of;
    }
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {
    pub use crate::fuel::debit_comfort_first;

    /// Fetches the fuel of a home for the day and burns it.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn draw_and_burn_with_locks(
        rules: &ck_economy::Rules,
        place: &mut ck_economy::PlaceState,
        pop_index: usize,
        prices: &[u64],
        ledger: &mut ck_economy::DailyConsumptionLedger,
        owners: &[Vec<u64>],
        allowances: &mut [Vec<u64>],
        degree_hours: u64,
        locks: &mut crate::contracts::PlaceEstateLocks,
        turn: &mut crate::OwnerTurn<'_>,
    ) -> Result<(), ck_economy::DataError> {
        crate::fuel::draw_and_burn_with_locks(
            rules,
            place,
            pop_index,
            prices,
            ledger,
            owners,
            allowances,
            degree_hours,
            locks,
            turn,
        )
    }
}

/// The meals of homes and what they credit.
pub mod meal_energy {
    pub use crate::meal_energy::{credit_meal, finish_noon_energy};
}
