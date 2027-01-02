//! What only the tests of `ck-economy-opening-replay` need of the private parts of this crate. It is in no production build.

/// The space that `stock` takes, of all goods or of those that one kind of storehouse keeps.
///
/// # Errors
/// Returns an error when the stock does not fit the goods or the sum overflows.
pub fn volume_used(
    rules: &crate::Rules,
    stock: &[u64],
    group: Option<usize>,
) -> Result<u128, crate::DataError> {
    crate::storage_capacity::volume_used(rules, stock, group)
}

/// Parts of `boat_wear`.
pub mod boat_wear {
    /// Forgets the way of a boat, as if none was worked out.
    pub fn forget_way(wear: &mut crate::state_records::work::BoatWear) {
        wear.way = None;
    }
}

/// Parts of `church_light`.
pub mod church_light {
    /// Lights the lamps of every church of the place for a day of play.
    ///
    /// # Errors
    /// Returns an error for invalid locks, plans or balances.
    pub fn burn(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        date: crate::Date,
        prices: &[u64],
        locks: &crate::contracts::PlaceEstateLocks,
        opened: &mut [u64],
    ) -> Result<(), crate::DataError> {
        crate::church_light::burn(rules, place, date, prices, locks, opened)
    }
}

/// Parts of `daily_recipe::keeping`.
pub mod keeping {
    /// How often this thread has planned a batch again.
    #[must_use]
    pub fn planned_again() -> usize {
        crate::daily_recipe::keeping::PLANNED_AGAIN.get()
    }
}

/// Parts of `food_energy`.
pub mod food_history {
    use crate::food_energy::FoodHistory;

    /// What this month's other days brought last year beyond what they have brought so far.
    #[must_use]
    pub fn still_to_come(history: &FoodHistory) -> u64 {
        history.still_to_come()
    }

    /// What the month this many months after this one is expected to bring, on its first day and on its other days.
    #[must_use]
    pub fn month_ahead(history: &FoodHistory, after: usize) -> [u64; 2] {
        history.month_ahead(after)
    }
}

/// Parts of `manure`.
pub mod manure {
    /// Whether a loaded record is one that a day can leave behind.
    #[must_use]
    pub fn valid(drying: &crate::manure::Drying) -> bool {
        drying.valid()
    }
}

/// Parts of `stored_feed`.
pub mod stored_feed {
    /// Whether no animal has eaten of the owners' free grain this noon.
    #[must_use]
    pub fn nothing_fed(building: &crate::BuildingState) -> bool {
        building.recipe_state.fed_units.is_empty()
    }

    /// Whether the opened feed of a building can have been left by feedings at a place with `pops` homes.
    #[must_use]
    pub fn valid_in(rules: &crate::Rules, pops: usize, building: &crate::BuildingState) -> bool {
        crate::stored_feed::valid_in(rules, pops, building)
    }
}
