//! What the moves of workers in `ck-economy-consumption` read of the private parts of this crate. Only tests make these moves, so it is in no production build.

pub use ck_economy_herds_upkeep::internal::consumption_tests::*;
/// What tests call of the module of this name.
pub mod church_light {
    /// The units of a good that fill what a church's month of light lacks.
    #[must_use]
    pub fn month_lacks(lamps: u64, opened: u64, year: u16, supply: u128) -> u128 {
        crate::church_light::Month::new(lamps, opened, year).lacks(supply)
    }
}

/// What tests call of the module of this name.
pub mod after_homes {
    /// The home fuels that `building` holds free, less what its own purposes claim of whole and opened stock.
    ///
    /// `building` is the building as its estate locks leave it.
    ///
    /// # Errors
    /// Returns an error for invalid rules, records, prices or stock.
    #[inline]
    pub fn spare_fuel(
        rules: &ck_economy::Rules,
        building: &ck_economy::BuildingState,
        year: u16,
        prices: &[u64],
    ) -> Result<
        ck_economy::internal::production_tests::state_records::SpareFuel,
        ck_economy::DataError,
    > {
        crate::fuel::after_homes::spare_fuel(rules, building, year, prices)
    }
}

/// What tests call of the module of this name.
pub mod payday_credits {
    /// Pays one class of claims on a store.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn settle_claim_class(
        rules: &ck_economy::Rules,
        prices: &[u64],
        pops: &mut [ck_economy::PopState],
        building: &mut ck_economy::BuildingState,
        output: &mut [u64],
        claims: &mut [u64],
        allow_stock: bool,
        building_index: usize,
        overflow: &mut ck_economy::internal::production_tests::state_records::PendingOverflow,
    ) -> Result<(), ck_economy::DataError> {
        crate::payday_credits::settle_claim_class(
            rules,
            prices,
            pops,
            building,
            output,
            claims,
            allow_stock,
            building_index,
            overflow,
        )
    }
}

/// What tests call of the module of this name.
pub mod room {
    /// Holds the room that the building's store has for these units by good when of its stock only `left` is still there.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn hold(
        rules: &ck_economy::Rules,
        building: &mut ck_economy::BuildingState,
        units: &std::collections::BTreeMap<u32, u64>,
        left: &[u64],
    ) -> Result<(), ck_economy::DataError> {
        crate::to_order::room::hold(rules, building, units, left)
    }
}

/// What tests call of the module of this name.
pub mod stock_receipts {
    /// How many of `offered` units of its own make an ordinary building would keep if it held `stock`.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn own_make_accepts(
        rules: &ck_economy::Rules,
        building: &ck_economy::BuildingState,
        stock: &[u64],
        good: usize,
        offered: u64,
    ) -> Result<u64, ck_economy::DataError> {
        crate::live_caps::own_make_accepts(rules, building, stock, good, offered)
    }

    /// The units of its own `good` that a building of any kind would keep now.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn own_store_room(
        rules: &ck_economy::Rules,
        building: &ck_economy::BuildingState,
        good: usize,
    ) -> Result<u64, ck_economy::DataError> {
        crate::live_caps::own_store_room(rules, building, good)
    }
}

/// What tests call of the module of this name.
pub mod supply {
    /// What a building keeps of each good.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn building_targets(
        rules: &ck_economy::Rules,
        place: &ck_economy::PlaceState,
        index: usize,
        prices: &[u64],
        missing_entry: &str,
    ) -> Result<
        Vec<ck_economy::internal::production_tests::state_records::Purpose>,
        ck_economy::DataError,
    > {
        crate::supply::building_targets(rules, place, index, prices, missing_entry)
            .map(|targets| targets.purposes)
    }
}

/// What tests call of the module of this name.
pub mod to_order {
    /// Whether what the building has begun to order fits its rules.
    #[inline]
    #[must_use]
    pub fn valid(
        rules: &ck_economy::Rules,
        definition: &ck_economy::BuildingType,
        building: &ck_economy::BuildingState,
    ) -> bool {
        crate::to_order::valid(rules, definition, building)
    }
}

/// What tests call of the module of this name.
pub mod yearly_projection {
    /// Project all recipe methods together for business value, holding the herd at today's heads.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn yearly_recipe_value(
        rules: &ck_economy::Rules,
        definition: &ck_economy::BuildingType,
        building: &ck_economy::BuildingState,
        year: u16,
        month: u8,
        prices: &[u64],
    ) -> Result<ck_sim::exact_ratio::ExactRatio, ck_economy::DataError> {
        crate::recipe::yearly_projection::yearly_recipe_value(
            rules, definition, building, year, month, prices,
        )
    }
}

/// The work that fills the room of a store that keeps food.
///
/// # Errors
/// Returns an error for a recipe or a stock that does not fit the rules.
pub fn work_for_room(
    keeper: &crate::daily_recipe::keeping::Keeper<'_>,
    recipe: &ck_economy::Recipe,
    batches: &ck_economy::fractions::Fraction,
    opened: impl FnOnce() -> Result<Vec<u64>, ck_economy::DataError>,
    past: &mut Option<u64>,
) -> Result<Option<ck_economy::fractions::Fraction>, ck_economy::DataError> {
    keeper.work_for_room(recipe, batches, opened, past)
}

/// Books what the morning has planned to make to order.
///
/// # Errors
/// Returns an error for a plan that does not fit the building.
pub fn book_orders(
    plan: &crate::daily_recipe::MorningPlan,
    rules: &ck_economy::Rules,
    definition: &ck_economy::BuildingType,
    state: &mut ck_economy::RecipeState,
) -> Result<(), ck_economy::DataError> {
    plan.book_orders(rules, definition, state)
}

/// What the morning's plan takes of each good.
///
/// # Errors
/// Returns an error for a plan that does not fit the building.
pub fn debits(
    plan: &crate::daily_recipe::MorningPlan,
    rules: &ck_economy::Rules,
    building: &ck_economy::BuildingState,
) -> Result<Vec<u64>, ck_economy::DataError> {
    plan.debits(rules, building)
}
