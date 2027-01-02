//! What the crates above this one need of its private parts: the day's step, and the start of the economy. It is no interface for other
//! callers, and `ck-economy-world` does not pass it on.

/// Trade jobs and their crews.
pub mod trade {
    pub use crate::trade::attendance::{accumulate_sick_days, count_days_away, take_days_away};
    pub use crate::trade::lifecycle::{
        give_freed_boats, give_vehicle, start_new_job, start_ready_with_locks,
    };
    pub use crate::trade::stock::take_waiting_with_locks;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::trade::{lifecycle::start_ready, stock::take_waiting, validate_trade_state};

    /// Fills a trade job with what it lacks and its trader holds.
    ///
    /// # Errors
    /// Returns an error for a job or stock that does not fit the rules.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn fill_job_with_locks(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        prices: &[u64],
        index: usize,
        locks: &crate::contracts::PlaceEstateLocks,
        store: &mut crate::food_lots::FoodStore<'_>,
    ) -> Result<(), crate::DataError> {
        crate::trade::stock::fill_job_with_locks(rules, place, prices, index, locks, store)
    }

    /// Takes `goods` for a job from a household's home store and owned shops, returning taken units per good.
    ///
    /// # Errors
    /// Returns an error for invalid holdings or contract locks.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[expect(
        clippy::too_many_arguments,
        reason = "Forwards the job's goods, animal needs, and stock slices directly to trade::stock::take."
    )]
    pub fn take_job_goods(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        prices: &[u64],
        pop: usize,
        goods: &[u64],
        animals: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        job_stock: &[u64],
        store: &mut crate::food_lots::FoodStore<'_>,
    ) -> Result<Vec<u64>, crate::DataError> {
        let mut ages = crate::spoilage::Ages::default();
        Ok(crate::trade::stock::take(
            rules, place, prices, pop, goods, animals, locks, job_stock, &mut ages, false, store,
        )?
        .goods)
    }

    /// The goods that a job got.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub struct JobGoods {
        /// The units of each good.
        pub goods: Vec<u64>,
    }

    /// Takes from a pop what it holds of the given needs, for a job.
    ///
    /// # Errors
    /// Returns an error for a job or stock that does not fit the rules.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the load it opens."
    )]
    pub fn take(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        prices: &[u64],
        pop: usize,
        goods: &[u64],
        animals: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        job_stock: &[u64],
        job_age: &mut crate::spoilage::Ages,
        for_vehicle: bool,
        store: &mut crate::food_lots::FoodStore<'_>,
    ) -> Result<JobGoods, crate::DataError> {
        crate::trade::stock::take(
            rules,
            place,
            prices,
            pop,
            goods,
            animals,
            locks,
            job_stock,
            job_age,
            for_vehicle,
            store,
        )
        .map(|taken| JobGoods { goods: taken.goods })
    }

    /// What [`take`] gives a new job of these needs, and the ages of its goods, on a copy of the place.
    ///
    /// # Errors
    /// Returns an error for a job or stock that does not fit the rules.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the preview it opens."
    )]
    pub fn try_take(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        prices: &[u64],
        pop: usize,
        goods: &[u64],
        animals: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        for_vehicle: bool,
        homes: &crate::food_lots::PlaceFood,
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<(JobGoods, crate::spoilage::Ages), crate::DataError> {
        crate::trade::stock::try_take(
            rules,
            place,
            prices,
            pop,
            goods,
            animals,
            locks,
            for_vehicle,
            homes,
            taste,
        )
        .map(|(taken, ages)| (JobGoods { goods: taken.goods }, ages))
    }

    /// The goods and animals that [`take`] for a vehicle would draw, without a copy of the place.
    ///
    /// # Errors
    /// Returns an error for a job or stock that does not fit the rules.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the preview it opens."
    )]
    pub fn preview_take_for_vehicle(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        supply_view: &crate::PlaceState,
        prices: &[u64],
        pop: usize,
        goods: &[u64],
        animals: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        sells: &[Vec<u128>],
        ownership: &[Vec<u64>],
        unlocked_herds: &[Vec<u64>],
        harnessed: &[Vec<u64>],
        homes: &crate::food_lots::PlaceFood,
        taste: Option<&crate::TasteSnapshot<'_>>,
    ) -> Result<(Vec<u64>, Vec<u64>), crate::DataError> {
        crate::trade::stock::preview_take_for_vehicle(
            rules,
            place,
            supply_view,
            prices,
            pop,
            goods,
            animals,
            locks,
            sells,
            ownership,
            unlocked_herds,
            harnessed,
            homes,
            taste,
        )
    }

    /// Takes units of a good from a pop: its store first, then its storehouse accounts. Nothing leaves it where they are too few.
    ///
    /// # Errors
    /// Returns an error for a pop that holds too little.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn pay_from_with_locks(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        units: u64,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<crate::spoilage::Ages, crate::DataError> {
        crate::trade::wages::pay_from_with_locks(rules, place, pop, good, units, locks)
    }
}

/// The trips under way.
pub mod expedition {
    pub use crate::expedition::dispatch_and_returns::{complete_return, plan_ticks};
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::expedition::hourly_travel_and_noon::advance_opening;
}

/// How a trader chooses a trip.
pub mod choose {
    pub use crate::choose::look_search::{LookTaste, look_taste};
    pub use crate::choose::trade_looks::run_first_looks;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::choose::trade_looks::run_looks_worked;
}
