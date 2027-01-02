//! Places of farms with the shipped methods, for the chains of work (CK-776).

use super::*;
pub(super) use ck_economy_production::fixtures::farm_plans::{FarmOf, method_at, place_of};

/// Lets a building have `milli` thousandths of a good open for its recipes, all of it kept for repairs or none.
pub(super) fn open(building: &mut BuildingState, rules: &Rules, id: &str, milli: u64, kept: bool) {
    building.recipe_state.pantry_milli.insert(id.into(), milli);
    if kept {
        let good = u32::try_from(crate::tests::good_at(rules, id)).unwrap();
        let lot = crate::building_condition::RepairReserveLot {
            pantry_milli: milli,
            earmarked_units: 0,
            reserved_milli: milli,
        };
        building.condition.repair_reserve = BTreeMap::from([(
            crate::building_condition::RepairSource::Building,
            BTreeMap::from([(good, lot)]),
        )]);
    }
}
