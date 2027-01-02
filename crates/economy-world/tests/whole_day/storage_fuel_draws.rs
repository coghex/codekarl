//! Tests for fuel storage.

use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use ck_economy::{DailyConsumptionLedger, Employment, StorageStart};
use ck_economy_consumption::fuel::draw_and_burn;
use ck_economy_consumption::internal::opening::building_supply_protection;
use ck_economy_opening::internal::opening_storage;

#[test]
fn storage_fuel_draw_uses_unassigned_barn_before_assigned_workshop() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].employment.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.buildings[0].stock.fill(0);
    let wood = good_at(&rules, "hardwood");
    place.buildings[0].stock[wood] = 1;
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
    barn.stock[wood] = 1;
    place.buildings.push(barn);
    let grain = good_at(&rules, "oats");
    let granary_row = StorageStart {
        kind: "granary".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "raised_timber".into(),
    };
    let mut granary = opening_storage(&rules, &place.pops, &granary_row, "fixture", 1).unwrap();
    granary.stock[grain] = 1;
    place.buildings.push(granary);
    place.pops[0]
        .employment
        .extend([Employment::default(), Employment::default()]);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1_000)
        .collect::<Vec<_>>();
    let (_, protected) = building_supply_protection(&rules, place, &prices).unwrap();
    assert_eq!(protected[0][wood], 1);
    assert_eq!(protected[1][wood], 0);
    let target = ck_economy::fuel::fuel_year_target(&rules, place, &place.pops[0]).unwrap();
    place.pops[0].consumption.hearth_milli = u64::try_from(target - 300).unwrap();
    let mut no_barn_wood = place.clone();
    no_barn_wood.buildings[1].stock[wood] = 0;
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].stock[wood], 1);
    assert_eq!(place.buildings[1].stock[wood], 0);
    draw_and_burn(&rules, &mut no_barn_wood, 0, &prices, &mut ledger).unwrap();
    assert_eq!(no_barn_wood.buildings[0].stock[wood], 0);
    assert_eq!(place.buildings[2].stock[grain], 1);
    assert_eq!(no_barn_wood.buildings[2].stock[grain], 1);
}
