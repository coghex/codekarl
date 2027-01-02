//! Assets protected from draws, from cargo to repair earmarks.

use ck_economy::contracts::{ContractBook, PlaceEstateLocks};

#[test]
fn ck499_survival_fuel_displaces_earmarks_after_unearmarked_make() {
    for has_make in [false, true] {
        let mut rules = ck_economy::fixtures::rules();
        rules.comfort_heat_pm = 0;
        let hardwood = ck_economy::fixtures::good(&rules, "hardwood");
        let good = u32::try_from(hardwood).unwrap();
        let mut place = ck_economy::fixtures::place(&rules, 1);
        place.dh_months = vec![0; 12];
        place.dh_month_days = vec![30; 12];
        let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
        ck_economy::fixtures::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[hardwood] = if has_make { 2 } else { 1 };
        if has_make {
            place.buildings[farm].monthly_make.insert(good, 1);
        }
        place.buildings[farm]
            .condition
            .repair_reserve
            .entry(ck_economy::building_condition::RepairSource::Building)
            .or_default()
            .insert(
                good,
                ck_economy::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
            );
        let target = ck_economy::fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap();
        assert!(target > 0);
        place.pops[0].consumption.hearth_milli = u64::try_from(target - 1).unwrap();
        let mut locks = PlaceEstateLocks::snapshot(&place, &ContractBook::default()).unwrap();
        let prices = place.prices_milli.clone();
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        crate::fuel::draw_and_burn_with_locks(
            &rules,
            &mut place,
            0,
            &prices,
            &mut ledger,
            &[vec![1000]],
            &mut [vec![0; rules.goods.len()]],
            0,
            &mut locks,
            &mut crate::OwnerTurn::outside(),
        )
        .unwrap();
        let building = &place.buildings[farm];
        let lot = &building.condition.repair_reserve
            [&ck_economy::building_condition::RepairSource::Building][&good];
        assert_eq!(building.stock[hardwood], u64::from(has_make));
        assert_eq!(building.monthly_make.get(&good).copied().unwrap_or(0), 0);
        assert_eq!(lot.earmarked_units, u64::from(has_make));
        assert_eq!(lot.reserved_milli, if has_make { 1000 } else { 0 });
    }
}

#[test]
fn ck499_survival_fuel_never_displaces_an_estate_lock() {
    let mut rules = ck_economy::fixtures::rules();
    rules.comfort_heat_pm = 0;
    let hardwood = ck_economy::fixtures::good(&rules, "hardwood");
    let good = u32::try_from(hardwood).unwrap();
    let mut place = ck_economy::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.dh_months = vec![0; 12];
    place.dh_month_days = vec![30; 12];
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 1);
    ck_economy::fixtures::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[hardwood] = 2;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(ck_economy::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            good,
            ck_economy::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
        );
    let target = ck_economy::fuel::fuel_year_target(&rules, &place, &place.pops[1]).unwrap();
    place.pops[1].consumption.hearth_milli = u64::try_from(target - 1).unwrap();
    let mut locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    crate::fuel::draw_and_burn_with_locks(
        &rules,
        &mut place,
        1,
        &prices,
        &mut ledger,
        &[vec![500, 500]],
        &mut [vec![0; rules.goods.len()], vec![0; rules.goods.len()]],
        0,
        &mut locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[hardwood], 1);
    assert_eq!(locks.building_good_split(farm, good).unwrap().old, 1);
    let lot = &place.buildings[farm].condition.repair_reserve
        [&ck_economy::building_condition::RepairSource::Building][&good];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (0, 0));
}

#[test]
fn fuel_and_clothing_open_only_unreserved_personal_units() {
    let rules = ck_economy::fixtures::rules();
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let cloth = ck_economy::fixtures::good(&rules, "woollen_cloth");
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[peat] = 10;
    place.pops[0].stock[cloth] = 4;
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].clothing_state.balance_tenths = 0;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].stock[peat] += 2;
    place.pops[0].stock[cloth] += 2;
    let mut locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    crate::fuel::draw_and_burn_with_locks(
        &rules,
        &mut place,
        0,
        &prices,
        &mut ledger,
        &[],
        &mut [vec![0; rules.goods.len()]],
        2400,
        &mut locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    crate::clothing::consume_with_locks(
        &rules,
        &mut place.pops[0],
        0,
        &prices,
        &mut ledger,
        &locks,
    )
    .unwrap();
    assert_eq!(place.pops[0].stock[peat], 10);
    assert_eq!(place.pops[0].stock[cloth], 4);
    assert_eq!((ledger.opened[peat], ledger.opened[cloth]), (2, 2));
}

#[test]
fn fuel_and_clothing_draw_only_unreserved_building_stock() {
    let rules = ck_economy::fixtures::rules();
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let cloth = ck_economy::fixtures::good(&rules, "woollen_cloth");
    let mut place = ck_economy::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 1);
    ck_economy::fixtures::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[peat] = 100;
    place.buildings[farm].stock[cloth] = 100;
    place.dh_months = vec![2400; 12];
    place.dh_month_days = vec![30; 12];
    place.pops[1].clothing_state.balance_tenths = 0;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let mut locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let owners = vec![vec![500, 500]];
    let mut allowances = vec![vec![0; rules.goods.len()]; 2];
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    crate::fuel::draw_and_burn_with_locks(
        &rules,
        &mut place,
        1,
        &prices,
        &mut ledger,
        &owners,
        &mut allowances,
        2400,
        &mut locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    crate::clothing::draw_with_locks(
        &rules,
        &mut place,
        1,
        &prices,
        &owners,
        &mut allowances,
        &locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[peat], 50);
    assert_eq!(place.buildings[farm].stock[cloth], 50);
}
