//! Estate-aware collection and wage draws.

use super::*;

#[test]
fn ck518_wage_draw_keeps_the_age_of_each_source() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let key = u32::try_from(oats).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].stock[oats] = 2;
    place.pops[0].consumption.stock_spoilage.set(key, 600_000);
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 2);
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(0)
        .or_default()
        .set(key, 400_000);
    let mut wage = pay_from_with_locks(
        &rules,
        &mut place,
        0,
        oats,
        3,
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .unwrap();
    assert_eq!(wage.get(key), 800_000);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 0);
    assert_eq!(
        place.buildings[house].recipe_state.account_spoilage[&0].get(key),
        200_000
    );
    let destination = place.pops[1].stock[oats];
    wage.transfer(
        &mut place.pops[1].consumption.stock_spoilage,
        key,
        3,
        3,
        destination,
        1,
    )
    .unwrap();
    assert_eq!(place.pops[1].consumption.stock_spoilage.get(key), 800_000);
}

#[test]
fn job_collection_leaves_personal_and_account_estate_goods_in_place() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 3);
    crate::swap_tests::account(&mut place, house, 1, oats, 15);
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut goods = vec![0; rules.goods.len()];
    goods[oats] = 10;
    let animals = vec![0; rules.herd_species.len()];
    let prices = place.prices_milli.clone();
    assert_eq!(
        wage_goods_with_locks(&rules, &place, 0, 1, 1, &locks).unwrap(),
        None
    );
    assert!(pay_from_with_locks(&rules, &mut place, 0, oats, 1, &locks).is_err());
    let super::super::stock::Taken { goods: held, .. } = take(
        &rules,
        &mut place,
        &prices,
        0,
        &goods,
        &animals,
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
    )
    .unwrap();
    assert_eq!(held[oats], 0);
    assert_eq!(place.pops[0].stock[oats], 4);
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        3
    );
    let super::super::stock::Taken { goods: other, .. } = take(
        &rules,
        &mut place,
        &prices,
        1,
        &goods,
        &animals,
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
    )
    .unwrap();
    assert_eq!(other[oats], 10);
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[1][oats],
        5
    );
    assert_eq!(place.buildings[house].stock[oats], 8);
}

#[test]
fn waiting_collection_respects_the_live_status_reserve() {
    let rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::cattle_farm(&rules, &mut place, 20, &[(0, 1)]);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    place.pops[0].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(crate::fractions::Fraction::integer(20)), None],
    });
    let mut animals = vec![0; rules.herd_species.len()];
    animals[cattle] = 1;
    let goods = vec![0; rules.goods.len()];
    let locks = crate::contracts::PlaceEstateLocks::default();
    let prices = place.prices_milli.clone();
    let mut without_status = place.clone();
    without_status.pops[0].consumption.status = None;
    let super::super::stock::Taken { herds: free, .. } = take(
        &rules,
        &mut without_status,
        &prices,
        0,
        &goods,
        &animals,
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
    )
    .unwrap();
    assert_eq!(
        free[cattle].heads, 1,
        "the ordinary offer is available without the status reserve"
    );
    let super::super::stock::Taken { herds: got, .. } = take(
        &rules,
        &mut place,
        &prices,
        0,
        &goods,
        &animals,
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
    )
    .unwrap();
    assert_eq!(got[cattle].heads, 0);
    assert_eq!(place.buildings[farm].herds[cattle], 20);
}

#[test]
fn waiting_collection_respects_the_estate_aware_reserve() {
    let rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    let farm = crate::swap_tests::cattle_farm(&rules, &mut place, 22, &[(0, 1), (1, 1)]);
    place.pops[0].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(crate::fractions::Fraction::integer(10)), None],
    });
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 1).unwrap();
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut animals = vec![0; rules.herd_species.len()];
    animals[0] = 1;
    let prices = place.prices_milli.clone();
    let super::super::stock::Taken { herds: got, .. } = take(
        &rules,
        &mut place,
        &prices,
        0,
        &vec![0; rules.goods.len()],
        &animals,
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
    )
    .unwrap();
    assert_eq!(got[0].heads, 0);
    assert_eq!(place.buildings[farm].herds[0], 22);
}

#[test]
fn job_collection_cannot_draw_another_owners_building_lock() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 1_000_000;
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut goods = vec![0; rules.goods.len()];
    goods[oats] = 1_000_000;
    let animals = vec![0; rules.herd_species.len()];
    let prices = place.prices_milli.clone();
    let super::super::stock::Taken { goods: got, .. } = take(
        &rules,
        &mut place,
        &prices,
        1,
        &goods,
        &animals,
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
    )
    .unwrap();
    assert!(got[oats] > 0);
    assert!(got[oats] <= 500_000);
    assert!(place.buildings[farm].stock[oats] >= 500_000);
}

/// One load from the food as it is divided at this moment.
#[expect(
    clippy::too_many_arguments,
    reason = "The same arguments as the load itself."
)]
fn take(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    animals: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    job_stock: &[u64],
    age: &mut crate::spoilage::Ages,
    for_vehicle: bool,
) -> Result<super::super::stock::Taken, crate::DataError> {
    let mut store = crate::food_lots::FoodStore::plain(rules, place, locks, prices)?;
    super::super::stock::take(
        rules,
        place,
        prices,
        pop,
        goods,
        animals,
        locks,
        job_stock,
        age,
        for_vehicle,
        &mut store,
    )
}
