//! Places of farms with the shipped methods, for the chains of work (CK-776).

use super::*;

/// A farm by the levels that stand on it, its units and what its store holds.
#[derive(Default)]
pub(super) struct FarmOf<'a> {
    pub(super) levels: &'a [(&'a str, u32)],
    pub(super) units: u32,
    pub(super) stock: &'a [(&'a str, u64)],
}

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

pub(super) fn method_at(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    farm.methods.iter().position(|item| item.id == id).unwrap()
}

/// Farms, every level staffed in full, in a place where nobody eats or heats a home.
pub(super) fn place_of(rules: &Rules, farms: &[FarmOf<'_>]) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 1);
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    for farm in farms {
        let index = crate::swap_tests::add_building(rules, &mut place, "farm", 1);
        let building = &mut place.buildings[index];
        building.method_levels = vec![0; def.methods.len()];
        for (method, levels) in farm.levels {
            building.method_levels[method_at(rules, method)] = *levels;
        }
        building.units = farm.units;
        building.condition.value = 90_000;
        building.stock.fill(0);
        for (good, units) in farm.stock {
            building.stock[crate::tests::good_at(rules, good)] = *units;
        }
        crate::tests::sync_levels(rules, building);
        building.levels = u32::try_from(building.level_records.len()).unwrap();
        for heads in [
            &mut building.herds,
            &mut building.herd_birth_carries,
            &mut building.herd_death_carries,
            &mut building.herd_product_carries,
        ] {
            *heads = vec![0; rules.herd_species.len()];
        }
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(rules, def, &building.level_records).unwrap();
        test_offers(def, building);
        let staff = def
            .methods
            .iter()
            .zip(&building.method_levels)
            .map(|(method, levels)| {
                u64::from(*levels)
                    * method
                        .jobs
                        .iter()
                        .map(|job| u64::from(job.places))
                        .sum::<u64>()
            })
            .sum();
        crate::swap_tests::own(&mut place, index, 0, staff);
    }
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    place
}
