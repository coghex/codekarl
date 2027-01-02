//! What the moves of workers in `ck-economy-consumption` read of the private parts of this crate. Only tests make these moves, so it is in no production build.

pub use ck_economy::internal::consumption_tests::*;
/// What tests call of the module of this name.
pub mod repair_progress {
    /// Take the repair quota from producer pools, preserving every exact remainder.
    /// Manager pools retain their days. The plan records only work actually taken.
    ///
    /// # Errors
    /// Rejects inconsistent pools, staffing, saved plan or calendar data.
    #[inline]
    pub fn take_daily_repair_work(
        definition: &crate::BuildingType,
        building: &mut crate::BuildingState,
        pools: &[crate::JobPool],
        staffed_micro: &[u64],
        days_in_month: u8,
    ) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, crate::DataError> {
        crate::building_condition::repair_progress::take_daily_repair_work(
            definition,
            building,
            pools,
            staffed_micro,
            days_in_month,
        )
    }
}
