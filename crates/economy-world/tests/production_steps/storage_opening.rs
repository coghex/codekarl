//! Stores of the opening: their records, and the order in which they are filled.

use ck_economy::internal::day::pop_store_limits;
use ck_economy::population::Sex;
use ck_economy::{BuildingForm, EconomyState, Employment, StorageStart};
use ck_economy_consumption::internal::opening::receive_building;
use ck_economy_contracts::internal::testing::receive_good;
use ck_economy_opening::internal::opening_storage;
use ck_economy_production::internal::opening::PlaceAssetStage;
use ck_economy_production::validate_level_records;
use ck_economy_world::fixtures::{
    flatten_pasture, good_at, shipped_production_fixture, shipped_rules,
};
use ck_sim::Canonical;

#[test]
fn loaded_storage_validates_its_owner_type_and_construction_method() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.employment = vec![Employment::default()];
    }
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    let mut decoded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_level_records(&rules, &decoded).unwrap();
    decoded.places[0].buildings[0].form = BuildingForm::Masonry;
    validate_level_records(&rules, &decoded).unwrap();
    decoded.places[0].buildings[0].storage = None;
    assert!(validate_level_records(&rules, &decoded).is_err());
}

#[test]
fn contract_receipts_fill_ordinary_buildings_then_granaries_then_barns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let oats = good_at(&rules, "oats");
    let (_, capacity) = pop_store_limits(
        &rules,
        place.pops[0].workers + place.pops[0].dependents,
        oats,
    )
    .unwrap();
    place.pops[0].stock[oats] =
        u64::try_from(capacity / u128::from(rules.goods[oats].volume_ml)).unwrap();
    let mut farm = place.buildings[0].clone();
    farm.stock.fill(0);
    receive_building(&rules, &mut farm, oats, u64::MAX).unwrap();
    farm.stock[oats] -= 10;
    let initial_farm = farm.stock[oats];
    let make_storage = |kind: &str, method: &str| {
        let row = StorageStart {
            kind: kind.into(),
            levels: 1,
            owner_type: "peasant".into(),
            method: method.into(),
        };
        let mut building = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
        assert!(building.employment[0].add_sex_job("keepers", Sex::Man, 1));
        building
    };
    let barn = make_storage("barn", "timber_wattle");
    let granary = make_storage("granary", "raised_timber");
    place.buildings = vec![farm, barn, granary];
    let assets = PlaceAssetStage::snapshot(place).unwrap();
    let receipt = receive_good(&assets, &rules, place, 0, oats, 2_000, false).unwrap();
    assert_eq!((receipt.held, receipt.unplaced), (2_000, 0));
    assert_eq!(place.buildings[0].stock[oats], initial_farm + 10);
    assert_eq!(place.buildings[2].stock[oats], 1_428);
    assert_eq!(place.buildings[1].stock[oats], 562);
}
