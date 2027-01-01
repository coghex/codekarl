//! Assets protected from draws, from cargo to repair earmarks.

use super::*;
use crate::TradeOrders as _;

#[test]
fn contract_cannot_draw_food_held_by_a_trade_job() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut source = crate::fixtures::place(&rules, 1);
    source.id = "source".into();
    source.pops[0].id = 11;
    let mut held = vec![0; rules.goods.len()];
    held[oats] = 10;
    source.trade.jobs.push(crate::Job {
        number: 1,
        pop: 0,
        kind: crate::JobKind::Held {
            origin: vec![0; rules.herd_species.len()],
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: held,
        animals: vec![0; rules.herd_species.len()],
        fleece: std::collections::BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(0),
    });
    let mut receiver = crate::fixtures::place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    let state = crate::fixtures::world(vec![source, receiver]);
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(world.available(11, resource), Ok(0));
    assert_eq!(world.transfer(11, 22, resource, 10), Ok(0));
    assert_eq!(world.state.places[0].trade.jobs[0].stock[oats], 10);
}

#[test]
fn contract_cannot_draw_an_expeditions_cargo() {
    let mut rules = crate::fixtures::herd_rules();
    let barley = crate::fixtures::good(&rules, "barley");
    let mut state = crate::expedition_tests::two_places(&mut rules);
    for (place_index, place) in state.places.iter_mut().enumerate() {
        for (pop_index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(place_index * 10 + pop_index + 1).unwrap();
        }
    }
    let now = GameTime::from_date(date(768, 3, 10)).unwrap().hours();
    state
        .order_trade(
            &rules,
            0,
            0,
            crate::expedition_tests::the_plan(&rules, 6, 5),
            now,
        )
        .unwrap();
    crate::trade::start_ready(&rules, &mut state.places[0], &mut state.trade, now, true).unwrap();
    assert_eq!(state.places[0].trade.expeditions[0].cargo[barley], 10);
    state.places[0].pops[0].stock[barley] = 0;
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), now).unwrap();
    let resource = Resource::Good(u32::try_from(barley).unwrap());
    assert_eq!(world.available(1, resource), Ok(0));
    assert_eq!(world.transfer(1, 11, resource, 10), Ok(0));
    assert_eq!(world.state.places[0].trade.expeditions[0].cargo[barley], 10);
}

#[test]
fn ck499_survival_fuel_displaces_earmarks_after_unearmarked_make() {
    for has_make in [false, true] {
        let mut rules = crate::fixtures::rules();
        rules.comfort_heat_pm = 0;
        let hardwood = crate::fixtures::good(&rules, "hardwood");
        let good = u32::try_from(hardwood).unwrap();
        let mut place = crate::fixtures::place(&rules, 1);
        place.dh_months = vec![0; 12];
        place.dh_month_days = vec![30; 12];
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[hardwood] = if has_make { 2 } else { 1 };
        if has_make {
            place.buildings[farm].monthly_make.insert(good, 1);
        }
        place.buildings[farm]
            .condition
            .repair_reserve
            .entry(crate::building_condition::RepairSource::Building)
            .or_default()
            .insert(
                good,
                crate::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
            );
        let target = crate::fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap();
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
            [&crate::building_condition::RepairSource::Building][&good];
        assert_eq!(building.stock[hardwood], u64::from(has_make));
        assert_eq!(building.monthly_make.get(&good).copied().unwrap_or(0), 0);
        assert_eq!(lot.earmarked_units, u64::from(has_make));
        assert_eq!(lot.reserved_milli, if has_make { 1000 } else { 0 });
    }
}

#[test]
fn ck499_survival_fuel_never_displaces_an_estate_lock() {
    let mut rules = crate::fixtures::rules();
    rules.comfort_heat_pm = 0;
    let hardwood = crate::fixtures::good(&rules, "hardwood");
    let good = u32::try_from(hardwood).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.dh_months = vec![0; 12];
    place.dh_month_days = vec![30; 12];
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[hardwood] = 2;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            good,
            crate::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
        );
    let target = crate::fuel::fuel_year_target(&rules, &place, &place.pops[1]).unwrap();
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
        [&crate::building_condition::RepairSource::Building][&good];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (0, 0));
}

#[test]
fn ck499_estate_displaces_repair_backing_before_both_order_books() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairReserveLot, RepairSource};
    let rules = crate::fixtures::shipped();
    let straw = crate::fixtures::good(&rules, "straw");
    let oats = crate::fixtures::good(&rules, "oats");
    let good = u32::try_from(straw).unwrap();
    let mut place = crate::fixtures::place(&rules, 3);
    for (pop, id) in place.pops.iter_mut().zip([42, 99, 101]) {
        pop.id = id;
    }
    place.pops[1].stock[oats] = 1_000_000;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    crate::swap_tests::own(&mut place, farm, 0, 8);
    crate::swap_tests::own(&mut place, farm, 1, 2);
    place.buildings[farm].stock[straw] = 35;
    place.buildings[farm].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::from([(
            "straw".into(),
            RepairAmount(ck_sim::exact_ratio::ExactRatio::from(12)),
        )]),
        plan: None,
    });
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(good, RepairReserveLot::new(12_000, 0, 12).unwrap());
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    crate::building_condition::apply_estate_capture(&mut place, &book, 42).unwrap();
    assert_eq!(
        book.estates[&42].buildings[&u32::try_from(farm).unwrap()][&Resource::Good(good)],
        28
    );
    let lot = &place.buildings[farm].condition.repair_reserve[&RepairSource::Building][&good];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (7, 7000));
    let read_books = |place: &crate::PlaceState, book: &ContractBook| {
        let locks = PlaceEstateLocks::snapshot(place, book).unwrap();
        let supply = locks.supply_view(place, &rules).unwrap();
        let price =
            crate::daily_market_orders_with_views(&rules, place, &supply, None, Some(&locks))
                .unwrap();
        let noon = crate::swap::PlaceMarketSnapshot::new(&rules, place, None, &locks).unwrap();
        let funded = noon.funded_orders().iter().flatten().filter_map(|row| {
            matches!(row.destination, crate::budget::Destination::BuildingInput { building, good } if building == farm && good == straw).then_some(row.funded)
        }).sum::<u128>();
        (price.buy_units[straw], funded)
    };
    assert_eq!(read_books(&place, &book), (0, 0));
    let resource = Resource::Good(good);
    book.credit.insert(101, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 101],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 28)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[straw], 7);
    assert_eq!(read_books(&world.places[0], &world.contracts), (28, 28));
}

#[test]
fn fuel_and_clothing_open_only_unreserved_personal_units() {
    let rules = crate::fixtures::rules();
    let peat = crate::fixtures::good(&rules, "peat");
    let cloth = crate::fixtures::good(&rules, "woollen_cloth");
    let mut place = crate::fixtures::place(&rules, 1);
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
    let rules = crate::fixtures::rules();
    let peat = crate::fixtures::good(&rules, "peat");
    let cloth = crate::fixtures::good(&rules, "woollen_cloth");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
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

#[test]
fn ck519_contract_draw_keeps_locked_old_and_spends_unlocked_make() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 10;
    let good = u32::try_from(oats).unwrap();
    place.buildings[farm].monthly_make.insert(good, 6);
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let mut world =
        WorldAssets::new(&rules, &crate::fixtures::world(vec![place]), &book, 0).unwrap();
    assert_eq!(world.transfer(2, 3, Resource::Good(good), 3), Ok(3));
    assert_eq!(world.state.places[0].buildings[farm].stock[oats], 7);
    assert_eq!(world.state.places[0].buildings[farm].monthly_make[&good], 3);
    assert_eq!(world.state.places[0].pops[2].stock[oats], 3);
}
