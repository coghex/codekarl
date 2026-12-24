//! Estate collection, lock ownership, and release.

use super::settlement_transactions::world_snapshot;
use super::*;

#[test]
fn ck517_sole_owner_estate_collection_and_release_after_reload() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [1, 3],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    crate::swap_tests::own(&mut place, farm, 0, 0);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    let held = |world: &crate::EconomyState| {
        let locks = PlaceEstateLocks::snapshot(&world.places[0], &world.contracts).unwrap();
        let mut supply = locks.supply_view(&world.places[0], &rules).unwrap();
        let shares = crate::resolve_owner_shares(&mut supply, farm).unwrap();
        crate::food_energy::held_kcal(&rules, &supply, 1, &[shares]).unwrap()
    };
    assert_eq!(held(&world), 0);
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    assert_eq!(held(&world), 0);
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[oats], 6);
    assert_eq!(held(&world), 243_600);
    assert_eq!(
        world.places[0].pops[2]
            .consumption
            .food_history
            .expected_kcal(),
        243_600
    );
    assert_eq!(
        world.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        0
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows one locked store from the saved estate to its settlement."
)]
fn saved_estate_settles_its_locked_building_stock_at_noon() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(
        book.estates[&1].buildings[&u32::try_from(farm).unwrap()][&resource],
        6
    );
    book.credit.insert(3, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [1, 3],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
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
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    let held = |world: &crate::EconomyState| {
        let place = &world.places[0];
        let locks = PlaceEstateLocks::snapshot(place, &world.contracts).unwrap();
        let mut supply = locks.supply_view(place, &rules).unwrap();
        let shares = crate::resolve_owner_shares(&mut supply, farm).unwrap();
        crate::food_energy::held_kcal(&rules, &supply, 1, &[shares]).unwrap()
    };
    assert_eq!(held(&world), 243_600);
    let mut released = world.clone();
    released.contracts.records.clear();
    run_noon_stage(
        &rules,
        &mut released,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(held(&released), 487_200);
    assert_eq!(
        released.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        0
    );
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[oats], 6);
    assert_eq!(world.places[0].pops[2].stock[oats], 6);
    assert_eq!(held(&world), 243_600);
    assert_eq!(
        world.places[0].pops[2]
            .consumption
            .food_history
            .expected_kcal(),
        243_600
    );
    assert_eq!(
        world.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        0
    );
    assert!(world.contracts.estates.is_empty());
    assert!(world.contracts.records.is_empty());
}

#[test]
fn lender_death_does_not_collect_from_the_borrower_or_change_credit() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut lender = crate::fixtures::place(&rules, 1);
    lender.id = "lender".into();
    lender.pops[0].id = 11;
    let mut borrower = crate::fixtures::place(&rules, 1);
    borrower.id = "borrower".into();
    borrower.pops[0].id = 22;
    borrower.pops[0].stock[oats] = 10;
    let mut book = ContractBook::default();
    book.capture_estate(&lender, 0).unwrap();
    book.credit.insert(22, Credit::new(600).unwrap());
    book.years.insert(
        22,
        CleanYear {
            owed: true,
            short: false,
        },
    );
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [11, 22],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            rate_pm: 10,
            principal: std::collections::BTreeMap::from([(
                resource,
                PrincipalPart {
                    millionths: 10_000_000,
                    rounded: false,
                },
            )])
            .into(),
            term_due_once: false,
        }],
    })
    .unwrap();
    lender.pops[0].workers = 0;
    lender.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![lender, borrower]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert_eq!(state.places[1].pops[0].stock[oats], 10);
    assert_eq!(book.credit[&22].value(), 600);
    assert_eq!(
        book.years[&22],
        CleanYear {
            owed: true,
            short: false
        }
    );
    assert!(book.records.is_empty());
}

#[test]
fn two_deceased_coowners_settle_distinct_shares_after_reload() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    place.pops[1].kind = "peasant".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let mut book = ContractBook::default();
    book.credit.insert(3, Credit::new(500).unwrap());
    for payer in [1, 2] {
        book.insert(Contract {
            kind: "loan".into(),
            parties: [payer, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
    }
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    book.capture_estate(&place, 1).unwrap();
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    let slot = u32::try_from(farm).unwrap();
    assert_eq!(book.estates[&1].buildings[&slot][&resource], 6);
    assert_eq!(book.estates[&2].buildings[&slot][&resource], 6);
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut world).unwrap();
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[oats], 0);
    assert_eq!(world.places[0].pops[2].stock[oats], 12);
    assert!(world.contracts.estates.is_empty());
    assert!(world.contracts.records.is_empty());
}

#[test]
fn estate_release_sends_personal_and_account_goods_to_church_first() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    let church = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
    place.buildings[church].method_levels[0] = 1;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 3);
    let hold = EstateHold::capture(&place, 0, &[0, 0], &BTreeMap::new()).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut stage_book = book.clone();
    release_settled_estates_in_world(&mut assets, &mut stage_book).unwrap();
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    assert_eq!(assets.state, state);
    assert_eq!(stage_book, book);
    assert!(assets.estates.is_empty());
    let place = &state.places[0];
    assert!(book.estates.is_empty());
    assert_eq!(place.pops[0].stock[oats], 0);
    assert_eq!(place.buildings[house].stock[oats], 0);
    assert_eq!(place.buildings[church].stock[oats], 7);
    assert_eq!(place.pops[1].stock[oats], 0);
}

/// Release the first pop's goods to a living labourer through both entry points, which must agree.
fn release_dead_pop(
    rules: &crate::Rules,
    mut place: crate::PlaceState,
    hold: EstateHold,
) -> (crate::EconomyState, ContractBook) {
    place.pops[1].kind = "labourer".into();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    book.estates.insert(hold.pop, hold);
    let mut assets = WorldAssets::new(rules, &state, &book, 0).unwrap();
    let mut stage_book = book.clone();
    release_settled_estates_in_world(&mut assets, &mut stage_book).unwrap();
    release_settled_estates(rules, &mut state, &mut book).unwrap();
    assert_eq!(assets.state, state);
    assert_eq!(stage_book, book);
    (state, book)
}

#[test]
fn estate_release_takes_personal_spoilage_with_the_goods() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let barley = crate::fixtures::good(&rules, "barley");
    let oats_key = u32::try_from(oats).unwrap();
    let barley_key = u32::try_from(barley).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    place.pops[0].stock[barley] = 6;
    let hold = EstateHold::capture(&place, 0, &[], &std::collections::BTreeMap::new()).unwrap();
    // Four barley lie outside the hold, so their share of the age must stay.
    place.pops[0].stock[barley] = 10;
    let ages = &mut place.pops[0].consumption.stock_spoilage;
    ages.set(oats_key, 800_000);
    ages.set(barley_key, 500_000);
    let (state, book) = release_dead_pop(&rules, place, hold);

    let (mut noon, mut noon_book) = (state.clone(), book);
    crate::spoilage::spoil_place(&rules, &mut noon.places[0], &mut noon_book).unwrap();
    crate::validate_food_state(&rules, &state).unwrap();
    let [dead, living] = &state.places[0].pops[..] else {
        panic!("two pops expected");
    };
    assert_eq!((dead.stock[oats], dead.stock[barley]), (0, 4));
    assert_eq!(dead.consumption.stock_spoilage.get(oats_key), 0);
    assert_eq!(dead.consumption.stock_spoilage.get(barley_key), 200_000);
    assert_eq!((living.stock[oats], living.stock[barley]), (4, 6));
}

#[test]
fn estate_release_takes_account_spoilage_with_the_goods() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let key = u32::try_from(oats).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[oats] = 4;
    place.pops[0].consumption.stock_spoilage.set(key, 800_000);
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 3);
    let mut ages = crate::spoilage::Ages::default();
    ages.set(key, 900_000);
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .insert(0, ages);
    let hold = EstateHold::capture(&place, 0, &[0], &std::collections::BTreeMap::new()).unwrap();
    let (state, book) = release_dead_pop(&rules, place, hold);

    let building = &state.places[0].buildings[house];
    assert_eq!(
        building.storehouse_accounts.as_ref().unwrap().pops[0][oats],
        0
    );
    assert_eq!(building.recipe_state.account_spoilage.get(&0), None);
    let (mut noon, mut noon_book) = (state.clone(), book);
    crate::spoilage::spoil_place(&rules, &mut noon.places[0], &mut noon_book).unwrap();
}

#[test]
fn estate_release_debits_the_comfort_set_aside_for_personal_fuel_only() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[0].stock[wood] = 3;
    place.pops[0].consumption.hearth_milli = 250;
    place.pops[0].consumption.comfort_milli = 3_100;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, wood, 5);
    let hold = EstateHold::capture(&place, 0, &[0], &std::collections::BTreeMap::new()).unwrap();
    let before = crate::fixtures::world(vec![place.clone()]);
    crate::validate_fuel_state(&rules, &before).unwrap();
    let (state, _) = release_dead_pop(&rules, place, hold);

    crate::validate_fuel_state(&rules, &state).unwrap();
    let dead = &state.places[0].pops[0];
    assert_eq!(dead.stock[wood], 0);
    assert_eq!(dead.consumption.hearth_milli, 250);
    // The account's five units never backed the set-aside, so releasing them must not lower it.
    assert_eq!(dead.consumption.comfort_milli, 100);
}

#[test]
fn estate_payment_debits_the_comfort_set_aside_for_personal_fuel() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let heat = |units: u64| {
        let heat = rules.goods[wood].category_supplied("fuel", u128::from(units));
        u64::try_from(heat).unwrap()
    };
    for (owed, left) in [(10, 0), (4, 6)] {
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        place.pops[1].kind = "labourer".into();
        place.pops[0].stock[wood] = 10;
        place.pops[0].consumption.hearth_milli = 0;
        place.pops[0].consumption.comfort_milli = heat(10);
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let resource = Resource::Good(u32::try_from(wood).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [42, 99],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(resource, owed)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        crate::validate_fuel_state(&rules, &state).unwrap();

        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        let dead = &state.places[0].pops[0];
        assert_eq!(dead.stock[wood], left);
        assert_eq!(dead.consumption.comfort_milli, heat(left));
        crate::validate_fuel_state(&rules, &state).unwrap();

        release_settled_estates(&rules, &mut state, &mut book).unwrap();
        let dead = &state.places[0].pops[0];
        assert_eq!(dead.stock[wood], 0);
        assert_eq!(dead.consumption.comfort_milli, 0);
        crate::validate_fuel_state(&rules, &state).unwrap();
    }
}

/// A dead pop with four held oats of its own and three in a storehouse account, which releases cleanly.
fn releasable_estate(rules: &crate::Rules) -> (crate::EconomyState, ContractBook, usize) {
    let oats = crate::fixtures::good(rules, "oats");
    let mut place = crate::fixtures::place(rules, 2);
    place.pops[0].id = 42;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    place.pops[1].id = 99;
    place.pops[1].kind = "labourer".into();
    place.pops[0].stock[oats] = 4;
    let house = crate::swap_tests::storehouse(rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 3);
    let hold = EstateHold::capture(&place, 0, &[0], &std::collections::BTreeMap::new()).unwrap();
    let state = crate::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    release_settled_estates(rules, &mut state.clone(), &mut book.clone()).unwrap();
    (state, book, house)
}

/// Both release entry points must return the error and change nothing.
fn assert_release_refused(
    rules: &crate::Rules,
    mut state: crate::EconomyState,
    mut book: ContractBook,
    error: &'static str,
) {
    let (state_before, book_before) = (state.clone(), book.clone());
    assert_eq!(
        release_settled_estates(rules, &mut state, &mut book),
        Err(error)
    );
    assert_eq!(state, state_before);
    assert_eq!(book, book_before);
    let mut world = WorldAssets::new(rules, &state, &book, 0).unwrap();
    let snapshot = world_snapshot(&world);
    assert_eq!(
        release_settled_estates_in_world(&mut world, &mut book),
        Err(error)
    );
    assert_eq!(world_snapshot(&world), snapshot);
    assert_eq!(book, book_before);
}

#[test]
fn estate_release_refuses_an_excessive_personal_age() {
    let rules = crate::fixtures::rules();
    let key = u32::try_from(crate::fixtures::good(&rules, "oats")).unwrap();
    let (mut state, book, _) = releasable_estate(&rules);
    // Four units allow at most five million.
    state.places[0].pops[0]
        .consumption
        .stock_spoilage
        .set(key, 5_000_001);
    assert_release_refused(&rules, state, book, "estate stock age invalid");
}

#[test]
fn estate_release_refuses_an_excessive_account_age() {
    let rules = crate::fixtures::rules();
    let key = u32::try_from(crate::fixtures::good(&rules, "oats")).unwrap();
    let (mut state, book, house) = releasable_estate(&rules);
    // Three units allow at most four million.
    let mut ages = crate::spoilage::Ages::default();
    ages.set(key, 4_000_001);
    state.places[0].buildings[house]
        .recipe_state
        .account_spoilage
        .insert(0, ages);
    assert_release_refused(&rules, state, book, "estate account age invalid");
}

#[test]
fn estate_release_refuses_an_empty_account_age_entry() {
    let rules = crate::fixtures::rules();
    let (mut state, book, house) = releasable_estate(&rules);
    state.places[0].buildings[house]
        .recipe_state
        .account_spoilage
        .insert(0, crate::spoilage::Ages::default());
    assert_release_refused(&rules, state, book, "estate account age invalid");
}

#[test]
fn estate_release_refuses_a_held_good_outside_the_rules() {
    let rules = crate::fixtures::rules();
    let (mut state, mut book, _) = releasable_estate(&rules);
    let place = &mut state.places[0];
    place.pops[0].stock.push(2);
    let hold = EstateHold::capture(place, 0, &[0], &std::collections::BTreeMap::new()).unwrap();
    assert_eq!(hold.personal[&u32::try_from(rules.goods.len()).unwrap()], 2);
    book.estates.insert(42, hold);
    assert_release_refused(&rules, state, book, "estate good invalid");
}

#[test]
fn estate_release_passes_to_commoners_then_records_unplaced_loss() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    place.pops[1].kind = "labourer".into();
    place.pops[0].stock[oats] = 4;
    let hold = EstateHold::capture(&place, 0, &[], &BTreeMap::new()).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    let mut state = crate::fixtures::world(vec![place]);
    let mut nobody = state.clone();
    nobody.places[0].pops[1].workers = 0;
    nobody.places[0].pops[1].dependents = 0;
    let mut nobody_book = book.clone();
    let mut traced = WorldAssets::new(&rules, &nobody, &nobody_book, 0).unwrap();
    let mut traced_book = nobody_book.clone();
    release_settled_estates_in_world(&mut traced, &mut traced_book).unwrap();
    assert_eq!(traced.stock_flows[0].alms_lost[oats], 4);
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    assert_eq!(state.places[0].pops[1].stock[oats], 4);
    release_settled_estates(&rules, &mut nobody, &mut nobody_book).unwrap();
    assert_eq!(nobody.places[0].counters.current.losses, 4);
    assert_eq!(nobody.places[0].pops[0].stock[oats], 0);
}

#[test]
fn held_personal_stock_is_not_shed_when_the_pop_dies() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 4;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger = crate::DailyConsumptionLedger::default();
    crate::shed_pop_surplus(&rules, &mut place, 0, &mut ledger, &locks).unwrap();
    assert_eq!(place.pops[0].stock[oats], 4);
}

#[test]
fn live_ownership_snapshot_preserves_unsettled_estate_share() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let hold = EstateHold::capture(&place, 0, &[500], &BTreeMap::new()).unwrap();
    let estates = BTreeMap::from([(42, hold)]);
    let mut stage = PlaceAssetStage::snapshot_with_estates(&place, &estates).unwrap();
    assert_eq!(stage.shares[farm], vec![0, 500]);
    let locks = BTreeMap::from([(
        (
            u32::try_from(farm).unwrap(),
            Resource::Good(u32::try_from(oats).unwrap()),
        ),
        6,
    )]);
    assert_eq!(stage.draw_good(&mut place, 1, oats, 12, &locks), Some(6));
    assert_eq!(place.buildings[farm].stock[oats], 6);
}

#[test]
fn successive_estate_captures_keep_each_deceased_owners_share() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut without_contract = ContractBook::default();
    assert_eq!(without_contract.capture_estate(&place, 0), Ok(()));
    assert!(without_contract.estates.contains_key(&42));
    let mut book = ContractBook::default();
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 99],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: Vec::new(),
    })
    .unwrap();
    assert_eq!(book.capture_estate(&place, 0), Ok(()));
    assert_eq!(book.capture_estate(&place, 1), Ok(()));
    let farm = u32::try_from(farm).unwrap();
    let good = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(book.estates[&42].owner_shares[&farm], 500);
    assert_eq!(book.estates[&99].owner_shares[&farm], 500);
    assert_eq!(book.estates[&42].buildings[&farm][&good], 6);
    assert_eq!(book.estates[&99].buildings[&farm][&good], 6);
}

#[test]
fn ck519_estate_holds_fix_make_split_and_release_it_as_old() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let building = u32::try_from(farm).unwrap();
    let good = u32::try_from(oats).unwrap();
    place.buildings[farm].monthly_make.insert(good, 8);
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    book.capture_estate(&place, 1).unwrap();
    assert_eq!(book.estates[&42].building_made[&building][&good], 2);
    assert_eq!(book.estates[&99].building_made[&building][&good], 6);
    let mut after_loss = book.clone();
    assert_eq!(
        after_loss.reconcile_good_locks(&place.id, building, good, 9),
        Ok(2)
    );
    assert_eq!(
        after_loss.estates[&42].buildings[&building][&Resource::Good(good)],
        5
    );
    assert_eq!(after_loss.estates[&42].building_made[&building][&good], 2);
    assert_eq!(after_loss.estates[&99].building_made[&building][&good], 4);
    book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let hold = book.estates.get_mut(&42).unwrap();
    assert_eq!(hold.draw_good(&mut place, good, 5), Some(5));
    assert_eq!(hold.building_made[&building][&good], 1);
    assert_eq!(place.buildings[farm].monthly_make[&good], 7);
    let mut state = crate::fixtures::world(vec![place]);
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    assert_eq!(state.places[0].buildings[farm].stock[oats], 7);
    assert!(state.places[0].buildings[farm].monthly_make.is_empty());
    assert!(book.estates.is_empty());
}

#[test]
fn a_released_estate_passes_its_free_vehicles_to_one_living_pop() {
    let rules = crate::fixtures::rules();
    for (church, labourers, receiver) in [(true, 1, 1), (false, 1, 2), (false, 0, 0)] {
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
        }
        if church {
            let house = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
            crate::swap_tests::own(&mut place, house, 1, 1);
        }
        place.pops[2].workers = labourers;
        place.pops[2].dependents = 0;
        for number in [1, 2] {
            place.trade.vehicles.push(crate::trade::Vehicle {
                number,
                kind: 0,
                pop: 0,
                free: true,
                materials: None,
            });
        }
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        crate::trade::validate_trade_state_at(&rules, &state, 0).unwrap();
        release_settled_estates(&rules, &mut state, &mut book).unwrap();
        crate::trade::validate_trade_state_at(&rules, &state, 0).unwrap();
        let owners: Vec<_> = state.places[0]
            .trade
            .vehicles
            .iter()
            .map(|vehicle| vehicle.pop)
            .collect();
        assert_eq!(owners, [receiver; 2]);
    }
}

#[test]
fn a_released_estate_keeps_the_vehicles_that_a_remaining_job_names() {
    use crate::expedition_tests::{the_plan, two_places};
    let mut rules = crate::fixtures::rules();
    let mut state = two_places(&mut rules);
    for number in [2, 3] {
        let mut vehicle = state.places[0].trade.vehicles[0].clone();
        vehicle.number = number;
        state.places[0].trade.vehicles.push(vehicle);
    }
    state.trade.vehicles = 3;
    for (index, pop) in state
        .places
        .iter_mut()
        .flat_map(|place| &mut place.pops)
        .enumerate()
    {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    // The first job is given up with its goods; the second still waits, so its vehicle is not free.
    for number in [1, 3] {
        let mut plan = the_plan(&rules, 6, 5);
        plan.vehicles = vec![number];
        state.order_trade(&rules, 0, 0, plan, 100).unwrap();
    }
    let place = &mut state.places[0];
    place.trade.jobs[0].given_up = Some(200);
    place.trade.vehicles[0].free = true;
    let trader = &mut place.pops[0];
    trader.workers = 1;
    trader.dependents = 0;
    trader.cells = crate::population::Population::default();
    trader.cells.men.adults = 1;
    let trade = place.trade.clone();
    crate::trade::validate_trade_state_at(&rules, &state, 200).unwrap();

    let man = crate::population::PersonCell {
        sex: crate::population::Sex::Man,
        stage: crate::population::Stage::Adult,
        childhood_mark: false,
    };
    state
        .remove_character_head_named("home", 0, man, "age")
        .unwrap();
    assert_eq!(state.places[0].trade, trade);
    let mut book = std::mem::take(&mut state.contracts);
    assert_eq!(book.estates.len(), 1);
    release_settled_estates(&rules, &mut state, &mut book).unwrap();
    crate::trade::validate_trade_state_at(&rules, &state, 200).unwrap();
    let place = &state.places[0];
    assert_eq!(place.trade.jobs, trade.jobs);
    let owners: Vec<_> = place
        .trade
        .vehicles
        .iter()
        .map(|vehicle| vehicle.pop)
        .collect();
    assert_eq!(owners, [0, 2, 0]);
}

#[test]
fn ck499_parallel_collapse_merges_only_its_place_estates() {
    let mut original = ContractBook::default();
    for (id, place) in [(1, "a"), (2, "b")] {
        let mut hold = EstateHold {
            pop: id,
            place: place.into(),
            ..EstateHold::default()
        };
        hold.buildings
            .entry(0)
            .or_default()
            .insert(Resource::Herd(0), 10);
        original.estates.insert(id, hold);
        original.estate_order.push(id);
    }
    let mut a = original.clone();
    let mut b = original.clone();
    *a.estates
        .get_mut(&1)
        .unwrap()
        .buildings
        .get_mut(&0)
        .unwrap()
        .get_mut(&Resource::Herd(0))
        .unwrap() = 6;
    *b.estates
        .get_mut(&2)
        .unwrap()
        .buildings
        .get_mut(&0)
        .unwrap()
        .get_mut(&Resource::Herd(0))
        .unwrap() = 7;
    let mut merged = original.clone();
    merged
        .merge_place_estate_changes(&original, &a, "a")
        .unwrap();
    merged
        .merge_place_estate_changes(&original, &b, "b")
        .unwrap();
    assert_eq!(merged.estates[&1].buildings[&0][&Resource::Herd(0)], 6);
    assert_eq!(merged.estates[&2].buildings[&0][&Resource::Herd(0)], 7);
    let saved = merged.clone();
    let mut reversed = original.clone();
    reversed
        .merge_place_estate_changes(&original, &b, "b")
        .unwrap();
    reversed
        .merge_place_estate_changes(&original, &a, "a")
        .unwrap();
    assert_eq!(reversed, saved);
    assert!(
        merged
            .merge_place_estate_changes(&original, &a, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
    let mut invalid_book = original.clone();
    invalid_book.next_number += 1;
    assert!(
        merged
            .merge_place_estate_changes(&original, &invalid_book, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
    let mut invalid = original.clone();
    invalid.estates.get_mut(&2).unwrap().personal.insert(0, 1);
    assert!(
        merged
            .merge_place_estate_changes(&original, &invalid, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
}

#[test]
fn two_unsettled_estates_dissolve_their_contract_without_credit_change() {
    let record = |a, b| Contract {
        kind: "fief".into(),
        parties: [a, b],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: Vec::new(),
    };
    let mut book = ContractBook::default();
    for pop in [1, 2, 3] {
        book.credit.insert(pop, Credit::new(500).unwrap());
    }
    book.estates.insert(
        1,
        EstateHold {
            pop: 1,
            place: "a".into(),
            ..EstateHold::default()
        },
    );
    book.estates.insert(
        2,
        EstateHold {
            pop: 2,
            place: "b".into(),
            ..EstateHold::default()
        },
    );
    book.estate_order = vec![1, 2];
    assert_eq!(book.insert(record(1, 2)), Some(1));
    assert_eq!(book.insert(record(1, 3)), Some(2));
    let mut restored = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let credit = restored.credit.clone();
    let estates = restored.estates.clone();
    assert_eq!(restored.dissolve_joint_estates(), vec![1]);
    assert_eq!(restored.credit, credit);
    assert_eq!(restored.estates, estates);
    assert!(restored.records.contains_key(&2));
    assert!(restored.dissolve_joint_estates().is_empty());
}

#[test]
fn estate_stage_dissolves_two_dead_sides_without_moving_either_hold() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut a = crate::fixtures::place(&rules, 1);
    a.id = "a".into();
    a.pops[0].id = 1;
    a.pops[0].stock[oats] = 4;
    let mut b = crate::fixtures::place(&rules, 1);
    b.id = "b".into();
    b.pops[0].id = 2;
    b.pops[0].stock[oats] = 7;
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(400).unwrap());
    book.credit.insert(2, Credit::new(600).unwrap());
    book.capture_estate(&a, 0).unwrap();
    book.capture_estate(&b, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let direction = |payer| Direction {
        given_value: 0,
        value_ahead: 0,
        payer,
        initial: OrderedBundle::default(),
        final_payment: BTreeMap::from([(resource, 10)]).into(),
        term: OrderedBundle::default(),
        principal: OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    book.insert(Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![direction(0), direction(1)],
    })
    .unwrap();
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let holds = book.estates.clone();
    let credit = book.credit.clone();
    let mut state = crate::fixtures::world(vec![a, b]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert!(book.records.is_empty());
    assert_eq!(book.estates, holds);
    assert_eq!(book.credit, credit);
    assert_eq!(
        (
            state.places[0].pops[0].stock[oats],
            state.places[1].pops[0].stock[oats]
        ),
        (4, 7)
    );
}
