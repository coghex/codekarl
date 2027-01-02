//! What the tests of `ck-economy-trade` read of the private parts of this crate, beside what the crate itself needs.

pub use ck_economy::internal::trade_tests::*;

/// The grass of the day.
#[cfg(any(test, feature = "test-fixtures"))]
pub mod grazing {
    /// Give out the day's grass at a place, from the animals as the morning finds them. The teams of vehicles at home and the animals held to
    /// pull one graze the ground of their owner's buildings first, up to the owner's part of it. Then a herd grazes what is left of the
    /// ground that its building claims, and other animals held for a job graze what the herds leave, again up to the owner's part.
    ///
    /// # Errors
    /// Returns an error for levels, species or owners that do not fit the rules.
    #[inline]
    pub fn allot(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        date: ck_sim::Date,
        access: &crate::grazing::GrazingAccess,
    ) -> Result<crate::grazing::Grass, crate::DataError> {
        crate::grazing::allot(rules, place, date, access)
    }

    /// Feed every group at a place once from its grass, and let the weakest starve. The animals that the morning's butchers took
    /// have gone by now, and their part of the grass feeds the rest of their group.
    ///
    /// # Errors
    /// Returns an error for grass of another place or impossible herds.
    #[inline]
    pub fn feed(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        grass: &crate::grazing::Grass,
        date: ck_sim::Date,
    ) -> Result<crate::grazing::Hunger, crate::DataError> {
        crate::grazing::feed(rules, place, grass, date)
    }
}
