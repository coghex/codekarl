//! What the homes of a place order of salted meat: the start and the farm's winter look reckon the same (CK-835).

use super::*;
use ck_economy::internal::switching::plan_place_switches;
use ck_economy_opening::internal::opening_salted_orders;

const GOOD: &str = "salted_meat";

/// The people of the place: the farm stands beside them and has nobody of its own.
const PEOPLE: u64 = 2000;

#[test]
fn the_start_orders_the_salted_meat_that_the_farms_look_writes() {
    let mut rules = shipped();
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 900), (GOOD.into(), 100)]);
    }
    let salted = good_at(&rules, GOOD);
    rules.goods[salted].pop_limit_milli = 1_000_000_000;

    let mut start = place(&rules, 1);
    start.pops[0].workers = PEOPLE;
    start.pops[0].dependents = 0;

    let mut farm = start.clone();
    keep_bees(&rules, &mut farm);
    farm.month_opening_prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    farm.salted_meat_orders = 7;
    // The farm looks on one day of the winter, and on no other.
    let mut written = Vec::new();
    for (month, days) in [(10, 31), (11, 30), (12, 31), (1, 31)] {
        for day in 1..=days {
            let date = Date {
                year: 769 + u16::from(month == 1),
                month,
                day,
                hour: 12,
            };
            let book = contracts::ContractBook::default();
            plan_place_switches(&rules, &mut farm, &coast(), date, 0, None, &book).unwrap();
            if farm.salted_meat_orders != 7 {
                written.push(farm.salted_meat_orders);
                farm.salted_meat_orders = 7;
            }
        }
    }

    let orders = opening_salted_orders(&rules, &start).unwrap();
    assert!(orders > 0);
    assert_eq!(written, [orders]);
    start.pops.clear();
    assert_eq!(opening_salted_orders(&rules, &start).unwrap(), 0);
}

/// Adds a farm with one level of bees, staffed in full, to the place.
fn keep_bees(rules: &Rules, place: &mut PlaceState) {
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "beekeeping")
        .unwrap();
    let index = add_building(rules, place, "farm", 1);
    let building = &mut place.buildings[index];
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[method] = 1;
    building.units = 2;
    building.condition.value = 90_000;
    building.stock.fill(0);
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
        derive_level_sums(rules, definition, &building.level_records).unwrap();
    for job in definition.methods.iter().flat_map(|method| &method.jobs) {
        building.wage_offers.entry(job.id.clone()).or_insert(0);
    }
    let jobs = &definition.methods[method].jobs;
    own(
        place,
        index,
        0,
        jobs.iter().map(|job| u64::from(job.places)).sum(),
    );
}

/// Pasture and bog by the sea.
fn coast() -> LandCounts {
    let grounds = ["pasture", "bog"];
    LandCounts {
        land_cells: grounds.map(|ground| (ground.into(), 60)).into(),
        fertility_pm: grounds.map(|ground| (ground.into(), 60_000)).into(),
        fertile_cells: 120,
        fertile_cells_by_terrain: grounds.map(|ground| (ground.into(), 60)).into(),
        sea: 20,
        shore: 5,
        ..Default::default()
    }
}
