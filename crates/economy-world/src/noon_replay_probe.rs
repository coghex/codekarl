//! What the tests of the replayed noon may do with the private work of a meal: each step as the meal takes it, and no more of what it
//! returns than whether it failed (CK-923).

use super::{
    BTreeMap, ConsumptionError, ConsumptionPhase, DailyConsumptionLedger, DataError, EconomyState,
    PlaceConsumptionInputs, PlaceState, Rules,
};
use crate::fixtures::noon_places::DATE;

pub(super) fn inputs<'a>(
    rules: &'a Rules,
    state: &'a EconomyState,
    prices: &'a [Vec<u64>],
) -> PlaceConsumptionInputs<'a> {
    // All maps are intentionally empty in these fixtures; the usual missing-place defaults apply.
    static EMPTY_HOURS: BTreeMap<String, u64> = BTreeMap::new();
    static EMPTY_LATITUDES: BTreeMap<String, i32> = BTreeMap::new();
    static EMPTY_HOSPITALITY: BTreeMap<(usize, usize), Vec<u64>> = BTreeMap::new();
    PlaceConsumptionInputs {
        phase: ConsumptionPhase::ExplicitMeal,
        pending: None,
        first_noon: false,
        rules,
        date: DATE,
        prices,
        degree_hours: &EMPTY_HOURS,
        latitudes: &EMPTY_LATITUDES,
        shelter: &EMPTY_HOURS,
        contracts: &state.contracts,
        culture_goods: &state.culture_goods,
        hospitality_lords: &EMPTY_HOSPITALITY,
        segments: true,
        foods: None,
    }
}

/// The private noon of every place of `source`, at the prices of `rows`.
pub(crate) struct NoonReplayProbe<'a>(PlaceConsumptionInputs<'a>);

impl<'a> NoonReplayProbe<'a> {
    /// The work of an ordinary noon, not the first one.
    #[must_use]
    pub(crate) fn new(rules: &'a Rules, source: &'a EconomyState, rows: &'a [Vec<u64>]) -> Self {
        let mut jobs = inputs(rules, source, rows);
        jobs.phase = ConsumptionPhase::Noon;
        jobs.first_noon = false;
        Self(jobs)
    }

    /// Every place in order, each on the running ledger.
    ///
    /// # Errors
    /// Returns the first error in the order of the places.
    pub(crate) fn serial(
        &self,
        places: &mut [PlaceState],
        ledger: &mut DailyConsumptionLedger,
    ) -> Result<(), DataError> {
        self.0.serial(places, ledger).map(|_| ())
    }

    /// The places side by side where that is safe, and in order otherwise.
    ///
    /// # Errors
    /// Asks for a replay when the work side by side failed, and returns the error of the work in order.
    pub(crate) fn run_private(
        &self,
        places: &mut [PlaceState],
        ledger: &mut DailyConsumptionLedger,
        parallel: bool,
    ) -> Result<(), ConsumptionError> {
        self.0.run_private(places, ledger, parallel).map(|_| ())
    }

    /// One place alone.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub(crate) fn consume_place(
        &self,
        index: usize,
        place: &mut PlaceState,
        prices: &[u64],
        ledger: &mut DailyConsumptionLedger,
    ) -> Result<(), DataError> {
        self.0
            .consume_place(index, place, prices, ledger)
            .map(|_| ())
    }

    /// Whether the places may be worked side by side.
    #[must_use]
    pub(crate) fn speculation_safe(&self, places: &[PlaceState]) -> bool {
        self.0.speculation_safe(places)
    }
}
