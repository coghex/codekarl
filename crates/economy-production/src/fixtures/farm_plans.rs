//! Farms of chosen levels, units and stock.

use crate::fixtures::level_farms::test_offers;
use crate::fixtures::{add_building, good_at, own, place, sync_levels};
use ck_economy::{PlaceState, Rules, derive_level_sums};

/// A farm by the levels that stand on it, its units and what its store holds.
#[derive(Default)]
pub struct FarmOf<'a> {
    pub levels: &'a [(&'a str, u32)],
    pub units: u32,
    pub stock: &'a [(&'a str, u64)],
}

pub fn method_at(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    farm.methods.iter().position(|item| item.id == id).unwrap()
}

/// Farms, every level staffed in full, in a place where nobody eats or heats a home.
pub fn place_of(rules: &Rules, farms: &[FarmOf<'_>]) -> PlaceState {
    let mut place = place(rules, 1);
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    for farm in farms {
        let index = add_building(rules, &mut place, "farm", 1);
        let building = &mut place.buildings[index];
        building.method_levels = vec![0; def.methods.len()];
        for (method, levels) in farm.levels {
            building.method_levels[method_at(rules, method)] = *levels;
        }
        building.units = farm.units;
        building.condition.value = 90_000;
        building.stock.fill(0);
        for (good, units) in farm.stock {
            building.stock[good_at(rules, good)] = *units;
        }
        sync_levels(rules, building);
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
        own(&mut place, index, 0, staff);
    }
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    place
}
