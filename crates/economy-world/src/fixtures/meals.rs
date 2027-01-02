//! The private passes of the meals of a day, for tests. They are in no production build.

/// What tests call of the module of this name.
pub mod daily_consumption {
    /// Holds supper as a step of its own.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules or has no noon before it.
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the meal it opens."
    )]
    pub fn run_supper_phase(
        rules: &ck_economy::Rules,
        state: &mut ck_economy::EconomyState,
        date: ck_sim::Date,
        prices: &[Vec<u64>],
        degree_hours: &std::collections::BTreeMap<String, u64>,
        latitudes: &std::collections::BTreeMap<String, i32>,
        shelter: &std::collections::BTreeMap<String, u64>,
        segments: Option<&mut Vec<ck_economy::daily_ledger::Segment>>,
        contract_stages: Option<Vec<ck_economy::contracts::PlaceAssetStage>>,
        parallel: bool,
    ) -> Result<(Vec<Vec<u16>>, ck_economy::DailyConsumptionLedger), ck_economy::DataError> {
        crate::daily_consumption::run_supper_phase(
            rules,
            state,
            date,
            prices,
            degree_hours,
            latitudes,
            shelter,
            segments,
            contract_stages,
            parallel,
        )
    }

    /// The day of consumption with its ledger.
    #[inline]
    pub fn run_daily_consumption_with_ledger(
        rules: &ck_economy::Rules,
        state: &mut ck_economy::EconomyState,
        date: ck_sim::Date,
    ) -> Result<(Vec<Vec<u16>>, ck_economy::DailyConsumptionLedger), ck_economy::DataError> {
        crate::daily_consumption::run_daily_consumption_with_ledger(rules, state, date)
    }

    /// How often the last meal built its figures of the place.
    #[inline]
    #[must_use]
    pub fn last_meal_cache_builds() -> (usize, usize) {
        crate::daily_consumption::last_meal_cache_builds()
    }

    /// The day of consumption at given prices.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn run_daily_consumption_at_prices(
        rules: &ck_economy::Rules,
        state: &mut ck_economy::EconomyState,
        date: ck_sim::Date,
        prices: &[Vec<u64>],
        degree_hours: &std::collections::BTreeMap<String, u64>,
        latitudes: &std::collections::BTreeMap<String, i32>,
        shelter: &std::collections::BTreeMap<String, u64>,
        segments: Option<&mut Vec<ck_economy::daily_ledger::Segment>>,
    ) -> Result<(Vec<Vec<u16>>, ck_economy::DailyConsumptionLedger), ck_economy::DataError> {
        crate::daily_consumption::run_daily_consumption_at_prices(
            rules,
            state,
            date,
            prices,
            degree_hours,
            latitudes,
            shelter,
            segments,
        )
    }

    /// The day of consumption at given prices, with the stages of the contracts.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn run_daily_consumption_at_prices_with_stages(
        rules: &ck_economy::Rules,
        state: &mut ck_economy::EconomyState,
        date: ck_sim::Date,
        prices: &[Vec<u64>],
        degree_hours: &std::collections::BTreeMap<String, u64>,
        latitudes: &std::collections::BTreeMap<String, i32>,
        shelter: &std::collections::BTreeMap<String, u64>,
        segments: Option<&mut Vec<ck_economy::daily_ledger::Segment>>,
        contract_stages: Option<Vec<ck_economy::contracts::PlaceAssetStage>>,
    ) -> Result<(Vec<Vec<u16>>, ck_economy::DailyConsumptionLedger), ck_economy::DataError> {
        crate::daily_consumption::run_daily_consumption_at_prices_with_stages(
            rules,
            state,
            date,
            prices,
            degree_hours,
            latitudes,
            shelter,
            segments,
            contract_stages,
        )
    }

    /// The day of consumption with all that it can be given.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn run_daily_consumption_impl(
        rules: &ck_economy::Rules,
        state: &mut ck_economy::EconomyState,
        date: ck_sim::Date,
        prices: &[Vec<u64>],
        degree_hours: &std::collections::BTreeMap<String, u64>,
        latitudes: &std::collections::BTreeMap<String, i32>,
        shelter: &std::collections::BTreeMap<String, u64>,
        segments: Option<&mut Vec<ck_economy::daily_ledger::Segment>>,
        contract_stages: Option<Vec<ck_economy::contracts::PlaceAssetStage>>,
        parallel: bool,
    ) -> Result<(Vec<Vec<u16>>, ck_economy::DailyConsumptionLedger), ck_economy::DataError> {
        crate::daily_consumption::run_daily_consumption_impl(
            rules,
            state,
            date,
            prices,
            degree_hours,
            latitudes,
            shelter,
            segments,
            contract_stages,
            parallel,
        )
    }

    /// The noon of a day alone.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn run_noon_consumption(
        rules: &ck_economy::Rules,
        state: &mut ck_economy::EconomyState,
        date: ck_sim::Date,
        prices: &[Vec<u64>],
        degree_hours: &std::collections::BTreeMap<String, u64>,
        latitudes: &std::collections::BTreeMap<String, i32>,
        shelter: &std::collections::BTreeMap<String, u64>,
        segments: Option<&mut Vec<ck_economy::daily_ledger::Segment>>,
        contract_stages: Option<Vec<ck_economy::contracts::PlaceAssetStage>>,
    ) -> Result<(Vec<Vec<u16>>, ck_economy::DailyConsumptionLedger), ck_economy::DataError> {
        crate::daily_consumption::run_noon_consumption(
            rules,
            state,
            date,
            prices,
            degree_hours,
            latitudes,
            shelter,
            segments,
            contract_stages,
        )
    }

    /// Gives away what a home holds too much of.
    #[inline]
    pub fn shed_pop_surplus(
        rules: &ck_economy::Rules,
        place: &mut ck_economy::PlaceState,
        giver: usize,
        ledger: &mut ck_economy::DailyConsumptionLedger,
        locks: &ck_economy::contracts::PlaceEstateLocks,
    ) -> Result<(), ck_economy::DataError> {
        crate::daily_consumption::shed_pop_surplus(rules, place, giver, ledger, locks)
    }
}
