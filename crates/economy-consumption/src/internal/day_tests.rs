//! What only the tests of whole days need of the private parts of this crate. It is in no production build.

use ck_economy::{
    DailyConsumptionLedger, EconomyState, PlaceState, Rules,
    contracts::{PlaceAssetStage, PlaceEstateLocks},
};

use crate::food_energy::{
    MealPlaceCache, NoonMeal, food_ahead::FoodAhead, last_resort::GrainRights,
};

/// What a place's meals share, held closed.
#[derive(Default)]
pub struct MealCache(MealPlaceCache);

impl MealCache {
    /// Whether it holds the figures of a place.
    #[must_use]
    pub fn is_populated(&self) -> bool {
        self.0.is_populated()
    }

    /// How often the stock beside the locks was worked out.
    #[must_use]
    pub fn locked_supply_builds(&self) -> usize {
        self.0.locked_supply_builds
    }

    /// How often the day's protected stock was worked out.
    #[must_use]
    pub fn protected_day_builds(&self) -> usize {
        self.0.protected_day_builds
    }
}

impl std::fmt::Debug for MealCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MealCache").finish_non_exhaustive()
    }
}

/// The diet of a meal, held closed.
pub struct Diet(pub(crate) crate::food_energy::draws_intake_and_targets::MealDiet);

impl std::fmt::Debug for Diet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diet").finish_non_exhaustive()
    }
}

/// How often a place's meals worked out the stock beside the locks, and the day's protected stock.
#[must_use]
pub const fn meal_cache_builds(cache: &MealPlaceCache) -> (usize, usize) {
    (cache.locked_supply_builds, cache.protected_day_builds)
}

/// A noon meal on a private place, with the cache of its meals.
#[expect(
    clippy::too_many_arguments,
    reason = "It passes on the arguments of the function it opens."
)]
pub fn feed_noon_at_prices_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    ahead: &FoodAhead,
    latitude_e4: i32,
    month: u8,
    ledger: &mut DailyConsumptionLedger,
    prices: &[u64],
    culture: Option<&[crate::culture_goods::CultureGood]>,
    locks: &PlaceEstateLocks,
    turn: &mut crate::owner_turn::TestOwnerTurn<'_>,
    cache: &mut MealCache,
) -> Option<NoonMeal> {
    crate::food_energy::meals_and_nutrients::feed_noon_at_prices_in_place(
        rules,
        place,
        pop,
        owners,
        allowances,
        ahead,
        latitude_e4,
        month,
        ledger,
        prices,
        culture,
        locks,
        &mut turn.0,
        &mut cache.0,
    )
}

/// The winter meal of a lord with his clients, where no home has taken grain yet.
#[expect(
    clippy::too_many_arguments,
    reason = "It passes on the arguments of the function it opens."
)]
pub fn feed_hospitality_lord(
    rules: &Rules,
    state: &mut EconomyState,
    lord_place: usize,
    lord_pop: usize,
    clients: &[u64],
    owners: &[Vec<Vec<u64>>],
    allowances: &mut [Vec<Vec<u64>>],
    stages: &mut [PlaceAssetStage],
    locks: &[PlaceEstateLocks],
    prices: &[Vec<u64>],
    latitude_e4: i32,
    month: u8,
    ledger: &mut DailyConsumptionLedger,
    opened: &mut [Vec<u64>],
) -> Option<NoonMeal> {
    let mut grain: Vec<_> = owners.iter().map(|_| GrainRights::default()).collect();
    crate::clientship::hospitality::feed_hospitality_lord(
        rules,
        state,
        lord_place,
        lord_pop,
        clients,
        owners,
        allowances,
        &mut grain,
        stages,
        locks,
        prices,
        latitude_e4,
        month,
        ledger,
        opened,
    )
}

/// What tests call of the module of this name.
pub mod draws_intake_and_targets {
    /// Feeds a home from its stores by a diet.
    #[inline]
    pub fn eat_kcal_with_diet(
        rules: &crate::Rules,
        next: &mut crate::PopState,
        requested: u64,
        diet: Option<&super::Diet>,
    ) -> Option<Vec<u128>> {
        crate::food_energy::draws_intake_and_targets::eat_kcal_with_diet(
            rules,
            next,
            requested,
            diet.map(|diet| &diet.0),
        )
    }

    /// The diet of a home at a meal.
    #[inline]
    pub fn meal_diet(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        pop_index: usize,
        prices: &[u64],
        culture: Option<&[crate::culture_goods::CultureGood]>,
    ) -> Option<super::Diet> {
        crate::food_energy::draws_intake_and_targets::meal_diet(
            rules, place, pop_index, prices, culture,
        )
        .map(super::Diet)
    }
}

/// What tests call of the module of this name.
pub mod meals_and_nutrients {
    /// What a person of each fed group burns and eats at one meal (CK-538 rule 14): the group's burn over its people, and
    /// that group's share of the kcal eaten over its people, each rounded once from its own exact value.
    #[inline]
    #[must_use]
    pub fn cell_energies(
        household: &crate::food_energy::HouseholdBurn,
        realised: u64,
    ) -> Option<Vec<Option<ck_economy::food_energy::CellEnergy>>> {
        crate::food_energy::meals_and_nutrients::cell_energies(household, realised)
    }
}
