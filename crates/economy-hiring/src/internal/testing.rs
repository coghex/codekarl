//! What only the tests of the crates above this one need of its private parts. It is in no production build.

use crate::{BuildingState, BuildingType, DataError, Rules};

/// Validates carried production fractions when method levels change.
///
/// # Errors
/// Returns an error if level dimensions or pools do not fit the rules.
pub fn validate_carries_across_levels(
    rules: &Rules,
    building: &mut BuildingState,
    definition: &BuildingType,
    old_levels: &[u32],
    levels: &[u32],
) -> Result<(), DataError> {
    crate::structural_losses::validate_carries_across_levels(
        rules, building, definition, old_levels, levels,
    )
}
