//! What the tests of `ck-economy-market` read of the private parts of this crate. It is in no production build.

pub use ck_economy::internal::market_tests::*;
/// The herds that buildings may have.
pub mod herd_capacity {
    /// The animals that each pop wants for each building.
    ///
    /// # Errors
    /// Returns an error for herds that do not fit the rules.
    pub fn herd_wants(
        rules: &crate::Rules,
        place: &crate::PlaceState,
    ) -> Result<Vec<Vec<Vec<u64>>>, crate::DataError> {
        crate::herd_capacity::herd_wants(rules, place)
    }
}

/// The status of pops.
pub mod status {
    use crate::status::HerdPlan;
    use std::collections::BTreeMap;

    /// The shares of the living owners of each building.
    #[must_use]
    pub fn owner_shares(
        place: &crate::PlaceState,
        book: &crate::contracts::ContractBook,
    ) -> Option<Vec<Vec<u16>>> {
        crate::status::owner_shares(place, book)
    }

    /// The heads that each owner's status adds to each building, by species.
    #[must_use]
    pub fn plan_increments(plan: &HerdPlan) -> &[Vec<Vec<u64>>] {
        &plan.increments
    }

    /// Whether the first owner's line has room for more heads, for the ordinary line and the one above it.
    #[must_use]
    pub fn plan_room(plan: &HerdPlan) -> &[[bool; 2]] {
        &plan.room
    }

    /// Whether an owner's line still wants heads, for the ordinary line and the one above it.
    #[must_use]
    pub fn plan_unmet(plan: &HerdPlan) -> &[[bool; 2]] {
        &plan.unmet
    }

    /// The status that holdings give to people of a kind.
    #[must_use]
    pub fn sample(
        profile: &crate::status::Profile,
        kind: &str,
        culture: &str,
        people: u64,
        wanted: u16,
        holdings: &BTreeMap<String, crate::fractions::Fraction>,
        luxuries_pm: u16,
    ) -> Option<Option<crate::status::Snapshot>> {
        crate::status::sample(
            profile,
            kind,
            culture,
            people,
            wanted,
            holdings,
            luxuries_pm,
        )
    }
}
