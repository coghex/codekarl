//! Fixtures shared across forecasts, sizing and worker placement tests.

use super::*;
pub(super) use ck_economy_production::fixtures::capacity_review::capacity_review_fixture;

/// Whether the saved levels of one method still fit once the sources are gone.
#[expect(
    clippy::too_many_arguments,
    reason = "The check needs the exact saved claims, the place and the sources."
)]
pub(super) fn saved_grounds_fit(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    def: &BuildingType,
    sources: &[&LevelRecord],
    target: &Method,
    grounds: &[Option<String>],
    ore_claims: &[crate::ore_claims::SavedOreClaim],
) -> Result<bool, DataError> {
    let method = def.methods.iter().position(|method| method.id == target.id);
    let saved = crate::PlannedLevels {
        method: u32::try_from(method.unwrap()).unwrap(),
        grounds: grounds.to_vec(),
        ore_claims: ore_claims.to_vec(),
    };
    saved_groups(rules, place, land, def, sources, &[&saved], (768, 5))
        .map(|groups| groups.is_some())
}
